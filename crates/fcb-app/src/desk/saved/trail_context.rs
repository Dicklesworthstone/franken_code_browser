#![forbid(unsafe_code)]

//! A persistent stdio consumer of the same frozen contextual review and
//! create-only batch writer used by the native host. All authority is held by
//! the saved session; wire ranges/IDs are never reinterpreted as new evidence.

use fcb::{ByteOffset, ByteRange};
use fcb::store::trail::{MAX_RATIONALE_BYTES, MAX_TRAIL_TITLE_BYTES};
use crate::host::saved_repository::trail::{SavedTrailWriteParent,
    context::SavedTrailContextWriteRequest};
use super::{SavedCommands, Failure, HostResponse, CheckpointSaveEffect, Sha256Digest,
    number, count, hex, raw_path};

fn text_hex(text: &str, limit: usize) -> Result<String, Failure> {
    if text.is_empty() { return Ok(String::new()); }
    String::from_utf8(hex(text, limit)?).map_err(|_| Failure::Protocol("DESK_INVALID_TEXT"))
}

impl SavedCommands {
    pub(super) fn execute_trail(&mut self, command: &str, args: &[&str],
        canceled: &mut impl FnMut() -> bool) -> Result<HostResponse, Failure> {
        match (command, args) {
            ("saved-trail-context", [token, generation, member, start, end, limit, source_bytes, reference_bytes]) => {
                let range = ByteRange::new(ByteOffset::new(number(start)?), ByteOffset::new(number(end)?))
                    .map_err(|_| Failure::Protocol("DESK_INVALID_RANGE"))?;
                Ok(self.get(number(token)?)?.prepare_trail_context(number(generation)?, count(member)?,
                    range, count(limit)?, number(source_bytes)?, number(reference_bytes)?, canceled)?)
            }
            ("saved-trail-context-page", [token, generation]) =>
                Ok(self.get(number(token)?)?.trail_context_page(number(generation)?, canceled)?),
            ("saved-trail-context-write", [token, operation, generation, mask, parent_generation,
                parent_digest, title, rationale, destination]) => {
                let parent_generation = number(parent_generation)?;
                let parent = if parent_generation == 0 {
                    if *parent_digest != "-" { return Err(Failure::Protocol("DESK_TRAIL_PARENT")); }
                    None
                } else {
                    let digest: [u8; 32] = hex(parent_digest, 32)?.try_into()
                        .map_err(|_| Failure::Protocol("DESK_TRAIL_PARENT"))?;
                    Some(SavedTrailWriteParent { generation: parent_generation, digest: Sha256Digest::new(digest) })
                };
                let title = text_hex(title, MAX_TRAIL_TITLE_BYTES)?;
                let rationale = text_hex(rationale, MAX_RATIONALE_BYTES)?;
                let destination = raw_path(destination)?;
                let operation = number(operation)?;
                let request = SavedTrailContextWriteRequest { operation, parent,
                    generation: number(generation)?, selected_mask: number(mask)?,
                    title: &title, rationale: &rationale, destination: &destination };
                let saved = self.get(number(token)?)?;
                let fresh = operation > saved.last_trail_write_attempt();
                let result = saved.write_trail_context(request, canceled);
                // Record an effect even when receipt construction/delivery has
                // failed. A stale retry must not advertise the preceding write
                // as a new request's filesystem mutation.
                let effect = if fresh { saved.last_trail_write_effect(operation) }
                    else { None }.unwrap_or(CheckpointSaveEffect::None);
                self.effect = effect;
                Ok(result?)
            }
            ("saved-trail-attach", [token, generation, path]) => {
                let path = raw_path(path)?;
                Ok(self.get(number(token)?)?.attach_trail(number(generation)?, &path, canceled)?)
            }
            ("saved-trail-page", [token, generation, offset, limit]) =>
                Ok(self.get(number(token)?)?.trail_page(number(generation)?, count(offset)?, count(limit)?, canceled)?),
            ("saved-trail-detach", [token, generation]) =>
                Ok(self.get(number(token)?)?.detach_trail(number(generation)?, canceled)?),
            ("saved-trail-write-receipt", [token, operation]) =>
                Ok(self.get(number(token)?)?.trail_write_receipt(number(operation)?, canceled)?),
            _ => Err(Failure::Protocol("DESK_SAVED_COMMAND_SYNTAX")),
        }
    }
}
