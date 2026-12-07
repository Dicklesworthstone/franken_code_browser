import Foundation

@main struct AtlasCameraTests {
    static var count = 0
    static func near(_ a: Double, _ b: Double, _ message: String, tolerance: Double = 0.000001) {
        precondition(abs(a - b) <= tolerance, "\(message): \(a) != \(b)")
        count += 1
    }
    static func trackpadRouting() {
        typealias Route = AtlasGestureRoute
        var route = Route()
        let pan = Route.wheel(overMap: true, precise: true, modified: false, trackpadZoom: false)
        precondition(pan == .pan)
        precondition(Route.wheel(overMap: true, precise: true, modified: true, trackpadZoom: false) == .zoom)
        precondition(Route.wheel(overMap: true, precise: false, modified: false, trackpadZoom: false) == .zoom)
        precondition(Route.wheel(overMap: true, precise: true, modified: false, trackpadZoom: true) == .zoom)
        precondition(Route.wheel(overMap: false, precise: false, modified: true, trackpadZoom: true) == .pass)

        let camera = AtlasCamera(), origin = CGPoint(x: 40, y: 60)
        camera.offsetX = origin.x
        camera.offsetY = origin.y
        let scale = camera.scale
        let samples: [(Route.Step, Route.Action, Double, Double)] = [
            (.begin, pan, 4, -1), (.update, .zoom, 7, 0), (.end, .pass, 0, 2),
            (.momentum, .pass, -1, 3), (.momentumEnd, .pass, 0, 1)
        ]
        for (step, candidate, dx, dy) in samples {
            precondition(route.action(at: step, underPointer: candidate) == .pan,
                         "Map pan survives modifier changes, crossing controls and finger lift")
            camera.scroll(dx: dx, dy: dy)
        }
        camera.tick(now: 10, viewport: CGSize(width: 500, height: 400))
        near(camera.offsetX, origin.x + 10, "horizontal pan uses signed native points")
        near(camera.offsetY, origin.y + 5, "momentum applies once even after crossing a control")
        near(camera.scale, scale, "unmodified two-finger panning never zooms")
        precondition(!camera.isAnimating && route.action(at: .momentum, underPointer: pan) == .pass)

        precondition(route.action(at: .begin, underPointer: .pass) == .pass)
        precondition(route.action(at: .update, underPointer: pan) == .pass)
        precondition(route.action(at: .end, underPointer: .zoom) == .pass)
        precondition(route.action(at: .momentumEnd, underPointer: pan) == .pass,
                     "Scroll begun in the navigator stays with the navigator over the map")
        precondition(route.action(at: .begin, underPointer: .zoom) == .zoom)
        precondition(route.action(at: .cancel, underPointer: pan) == .zoom)
        precondition(route.action(at: .momentum, underPointer: pan) == .pass,
                     "A canceled gesture cannot lend a camera to later momentum")
        precondition(route.action(at: .discrete, underPointer: .zoom) == .zoom)
        precondition(route.action(at: .discrete, underPointer: .pass) == .pass,
                     "Independent mouse-wheel events are routed at the current hit")
    }

    static func streamedSearchFocus() {
        let layout = UUID(), request = UUID()
        let size = CGSize(width: 800, height: 600), center = CGPoint(x: 400, y: 300)
        let overview = CGRect(x: 0, y: 0, width: 4096, height: 4096)
        let parcel = CGRect(x: 200, y: 450, width: 720, height: 1000)
        let band = CGRect(x: 250, y: 1300, width: 550, height: 18)
        for reducedMotion in [false, true] {
            let camera = AtlasCamera()
            camera.reducedMotion = reducedMotion
            camera.bindNavigation(to: layout)
            precondition(camera.fit(bounds: overview, viewport: size))
            let original = camera.worldPoint(at: center), initialScale = camera.scale
            precondition(camera.navigateFocus(bounds: parcel, viewport: size, revision: layout, awaitingMatch: request))
            precondition(!camera.refineMatchFocus(UUID(), bounds: band, viewport: size, revision: layout))
            precondition(!camera.refineMatchFocus(request, bounds: band, viewport: size, revision: UUID()))
            precondition(camera.refineMatchFocus(request, bounds: band, viewport: size, revision: layout))
            precondition(!camera.refineMatchFocus(request, bounds: band, viewport: size, revision: layout))
            for i in 0...360 { camera.tick(now: Double(i) / 120, viewport: size) }
            near(camera.worldPoint(at: center).y, band.midY, "cold search lands at the verified row")
            precondition(camera.retainedNavigationCount == 1 && camera.goBack(viewport: size, revision: layout))
            for i in 0...360 { camera.tick(now: 5 + Double(i) / 120, viewport: size) }
            near(camera.worldPoint(at: center).x, original.x, "Back skips the interim parcel")
            near(camera.scale, initialScale, "Back restores original overview scale")
            precondition(camera.goForward(viewport: size, revision: layout))
            for i in 0...360 { camera.tick(now: 10 + Double(i) / 120, viewport: size) }
            near(camera.worldPoint(at: center).y, band.midY, "Forward restores exact search landing")
        }

        let camera = AtlasCamera()
        camera.reducedMotion = true
        camera.bindNavigation(to: layout)
        precondition(camera.navigateFocus(bounds: parcel, viewport: size, revision: layout))
        let previous = camera.retainedNavigationCount
        precondition(camera.navigateFocus(bounds: parcel, viewport: size, revision: layout, awaitingMatch: request))
        precondition(camera.retainedNavigationCount == previous)
        precondition(camera.refineMatchFocus(request, bounds: band, viewport: size, revision: layout))
        precondition(camera.retainedNavigationCount == previous + 1 && camera.goBack(viewport: size, revision: layout))
        near(camera.worldPoint(at: center).y, parcel.midY, "already-framed parcel remains the original Back destination")

        for action in 0..<5 {
            precondition(camera.navigateFocus(bounds: parcel, viewport: size, revision: layout, awaitingMatch: request))
            switch action {
            case 0: camera.scroll(dx: 12, dy: -1)
            case 1: camera.steerZoom(by: 1.4, at: center, immediate: true)
            case 2:
                camera.drag(translation: CGSize(width: 3, height: 4), now: 18)
                camera.endPan(now: 18)
            case 3: camera.cancelMatchFocus(request)
            default: precondition(camera.navigateFocus(bounds: overview, viewport: size, revision: layout))
            }
            let explored = camera.worldPoint(at: center)
            precondition(!camera.refineMatchFocus(request, bounds: band, viewport: size, revision: layout))
            precondition(camera.worldPoint(at: center) == explored, "late geometry cannot interrupt newer navigation")
        }
    }

    static func semanticFolderPlaces() {
        let revision = UUID(), replacement = UUID()
        let viewport = CGSize(width: 800, height: 600)
        let parcel = CGRect(x: 100, y: 200, width: 100, height: 200)
        let camera = AtlasCamera()
        camera.bindNavigation(to: revision)
        precondition(camera.presentationCenter(revision: revision) == nil,
            "a replacement layout cannot snapshot the preceding layout's coordinates")
        precondition(camera.fit(bounds: parcel, viewport: viewport))
        camera.scale = 3
        camera.offsetX = 400 - 125 * 3
        camera.offsetY = 300 - 260 * 3
        let saved = camera.presentationAnchor(relativeTo: parcel, revision: revision)!
        precondition(camera.pendingPresentationAnchor(relativeTo: parcel, revision: revision) == nil,
            "ordinary explored poses do not keep a stale preferred file anchor")
        near(saved.relativeX, 0.25, "semantic parcel x")
        near(saved.relativeY, 0.3, "semantic parcel y")
        near(saved.zoomFactor, 1, "zoom relative to fitting original parcel")
        precondition(camera.presentationAnchor(relativeTo: parcel, revision: replacement) == nil)
        camera.bindNavigation(to: replacement)
        precondition(camera.presentationCenter(revision: replacement) == nil)
        let reflowed = CGRect(x: 1000, y: 1000, width: 200, height: 400)
        precondition(camera.restorePresentationAnchor(saved, relativeTo: reflowed, revision: replacement))
        let larger = CGSize(width: 1200, height: 800)
        camera.updateViewport(larger)
        near(camera.scale, 2, "restored zoom uses replacement parcel and current viewport")
        near(camera.worldPoint(at: CGPoint(x: 600, y: 400)).x, 1050, "reflowed semantic center x")
        near(camera.worldPoint(at: CGPoint(x: 600, y: 400)).y, 1120, "reflowed semantic center y")
        let roundTrip = camera.presentationAnchor(relativeTo: reflowed, revision: replacement)!
        near(roundTrip.relativeX, saved.relativeX, "reflow round-trip x")
        near(roundTrip.relativeY, saved.relativeY, "reflow round-trip y")
        near(roundTrip.zoomFactor, saved.zoomFactor, "reflow round-trip zoom")
        precondition(camera.retainedNavigationCount == 0,
            "cross-folder restoration does not manufacture camera history in an unrelated coordinate frame")

        let hidden = AtlasCamera(), hiddenRevision = UUID(), refreshedRevision = UUID()
        hidden.bindNavigation(to: hiddenRevision)
        precondition(hidden.restorePresentationAnchor(saved, relativeTo: reflowed, revision: hiddenRevision),
            "a hidden atlas can stage a validated semantic place")
        near(hidden.scale, 0.2, "staging without geometry does not apply a fictitious viewport")
        near(hidden.presentationCenter(revision: hiddenRevision)!.x, 1050, "pending place has a semantic center")
        precondition(hidden.presentationAnchor(relativeTo: reflowed, revision: hiddenRevision) == saved)
        precondition(hidden.pendingPresentationAnchor(relativeTo: reflowed, revision: hiddenRevision) == saved,
            "hidden pending intent identifies its exact preferred parcel")
        hidden.updateViewport(CGSize(width: Double.nan, height: 600))
        near(hidden.scale, 0.2, "invalid geometry does not consume pending restoration")
        hidden.bindNavigation(to: refreshedRevision, preservingHistory: true)
        precondition(hidden.presentationCenter(revision: refreshedRevision) == nil,
            "even a same-root refresh cannot silently reuse unverified pending parcel geometry")
        hidden.updateViewport(larger)
        near(hidden.scale, 0.2, "old revision cannot apply its pending place after rebinding")
        precondition(!hidden.restorePresentationAnchor(saved, relativeTo: reflowed, revision: hiddenRevision))
        precondition(hidden.restorePresentationAnchor(saved, relativeTo: reflowed, revision: refreshedRevision),
            "the owner can resolve the raw path in the accepted refreshed layout and reissue its place")
        hidden.updateViewport(larger)
        near(hidden.scale, 2, "requalified hidden place restores")
        near(hidden.worldPoint(at: CGPoint(x: 600, y: 400)).y, 1120, "requalified hidden center")

        let deferred = AtlasCamera(), deferredRevision = UUID()
        deferred.bindNavigation(to: deferredRevision)
        precondition(deferred.restorePresentationAnchor(saved, relativeTo: reflowed, revision: deferredRevision))
        deferred.updateViewport(viewport)
        near(deferred.scale, 1.5, "first usable geometry applies deferred anchor")
        precondition(deferred.pendingPresentationAnchor(relativeTo: reflowed, revision: deferredRevision) == nil,
            "consumed restoration cannot override a later nearest-parcel snapshot")
        near(deferred.worldPoint(at: CGPoint(x: 400, y: 300)).x, 1050, "deferred anchor center")
        deferred.scroll(dx: 17, dy: 23)
        let movedX = deferred.offsetX, movedY = deferred.offsetY
        deferred.updateViewport(larger)
        near(deferred.offsetX, movedX, "resizing cannot replay an already consumed place over a manual pan")
        near(deferred.offsetY, movedY, "manual pan survives later geometry")

        let interrupted = AtlasCamera(), interruptedRevision = UUID()
        interrupted.bindNavigation(to: interruptedRevision)
        precondition(interrupted.restorePresentationAnchor(saved, relativeTo: reflowed, revision: interruptedRevision))
        interrupted.scroll(dx: 7, dy: 9)
        interrupted.updateViewport(viewport)
        near(interrupted.offsetX, 7, "direct input cancels a not-yet-presented anchor")
        near(interrupted.offsetY, 9, "canceled pending anchor cannot take over later")

        let overview = AtlasCamera(), overviewRevision = UUID()
        overview.contentBounds = CGRect(x: 100, y: 200, width: 1600, height: 1200)
        overview.bindNavigation(to: overviewRevision)
        precondition(overview.restorePresentationFit(revision: overviewRevision))
        near(overview.scale, 0.2, "hidden overview waits for geometry")
        overview.updateViewport(viewport)
        near(overview.scale, 0.48, "missing-file fallback fits the accepted directory")
        near(overview.worldPoint(at: CGPoint(x: 400, y: 300)).x, 900, "overview center x")
        near(overview.worldPoint(at: CGPoint(x: 400, y: 300)).y, 800, "overview center y")
        precondition(!overview.restorePresentationFit(revision: UUID()), "stale overview is refused")
        overview.contentBounds = .zero
        precondition(!overview.restorePresentationFit(revision: overviewRevision), "empty geometry cannot stage a fit")

        let dense = AtlasCamera(), denseRevision = UUID()
        dense.fillsViewport = true
        dense.contentBounds = CGRect(x: 0, y: 0, width: 1000, height: 1000)
        dense.bindNavigation(to: denseRevision)
        dense.updateViewport(viewport)
        let distant = AtlasParcelCameraAnchor(relativeX: -2, relativeY: 3, zoomFactor: 0.000001)!
        precondition(dense.restorePresentationAnchor(distant, relativeTo: parcel, revision: denseRevision))
        near(dense.scale, 0.8, "restored dense view still covers the viewport")
        precondition(dense.offsetX <= 0 && dense.offsetX + 1000 * dense.scale >= 800)
        precondition(dense.offsetY <= 0 && dense.offsetY + 1000 * dense.scale >= 600)
        let priorScale = dense.scale, priorX = dense.offsetX, priorY = dense.offsetY
        precondition(!dense.restorePresentationAnchor(saved, relativeTo: .zero, revision: denseRevision))
        precondition(!dense.restorePresentationAnchor(saved,
            relativeTo: CGRect(x: Double.infinity, y: 0, width: 1, height: 1), revision: denseRevision))
        near(dense.scale, priorScale, "invalid parcel does not change scale")
        near(dense.offsetX, priorX, "invalid parcel does not change x")
        near(dense.offsetY, priorY, "invalid parcel does not change y")
        precondition(AtlasParcelCameraAnchor(relativeX: .nan, relativeY: 0, zoomFactor: 1) == nil)
        precondition(AtlasParcelCameraAnchor(relativeX: 0, relativeY: .infinity, zoomFactor: 1) == nil)
        precondition(AtlasParcelCameraAnchor(relativeX: 1_000_001, relativeY: 0, zoomFactor: 1) == nil)
        precondition(AtlasParcelCameraAnchor(relativeX: 0, relativeY: 0, zoomFactor: 0) == nil)
        precondition(AtlasParcelCameraAnchor(relativeX: 0, relativeY: 0, zoomFactor: .infinity) == nil)
        precondition(AtlasParcelCameraAnchor(relativeX: 0, relativeY: 0, zoomFactor: 1_000_001) == nil)
    }

    static func fileFocusAtZoomLimit() {
        let span = 16 / AtlasCamera.maximumScale
        precondition(AtlasCamera.needsFileFocus(CGRect(x: 2, y: 3, width: span / 2, height: 4)))
        precondition(AtlasCamera.needsFileFocus(CGRect(x: 2, y: 3, width: 4, height: span / 2)))
        precondition(!AtlasCamera.needsFileFocus(CGRect(x: 2, y: 3, width: span, height: span)))
        precondition(!AtlasCamera.needsFileFocus(.zero) && !AtlasCamera.needsFileFocus(.infinite))
        let frame = AtlasPresentedFrame(), layout = UUID(), content = UUID(), point = CGPoint(x: 12, y: 8)
        func hit(_ factor: Double) -> CGPoint? {
            frame.zoomLimitPoint(at: point, by: factor, revision: layout, contentRevision: content)
        }
        frame.record(revision: layout, scale: AtlasCamera.maximumScale / 2, offset: .zero, contentRevision: content)
        precondition(hit(2) == nil, "A projected next scale cannot promote the parcel under an earlier frame")
        frame.record(revision: layout, scale: AtlasCamera.maximumScale, offset: point, contentRevision: content)
        precondition(hit(1.01) == .zero && hit(1) == nil && hit(0.5) == nil && hit(.nan) == nil)
        precondition(frame.zoomLimitPoint(at: point, by: 2, revision: layout, contentRevision: UUID()) == nil)
        precondition(frame.zoomLimitPoint(at: point, by: 2, revision: UUID(), contentRevision: content) == nil)
    }

    static func main() {
        streamedSearchFocus()
        trackpadRouting()
        fileFocusAtZoomLimit()
        semanticFolderPlaces()
        let receipt = AtlasPresentedFrame()
        let revision = UUID(), replacement = UUID()
        let tap = CGPoint(x: 140, y: 260)
        precondition(receipt.worldPoint(at: tap, revision: revision) == nil,
                     "input cannot target a scene before its first accepted frame")
        receipt.record(revision: revision, scale: 2, offset: CGPoint(x: 100, y: 200))
        let visiblePoint = receipt.worldPoint(at: tap, revision: revision)!
        near(visiblePoint.x, 20, "hit uses accepted scale x")
        near(visiblePoint.y, 30, "hit uses accepted offset y")
        let unpresented = AtlasCamera()
        unpresented.scale = 8; unpresented.offsetX = 900
        precondition(unpresented.worldPoint(at: tap) != visiblePoint,
                     "pending gesture transform differs from visible hit geometry")
        precondition(receipt.worldPoint(at: tap, revision: revision) == visiblePoint,
                     "unpresented camera motion cannot change click coordinates")
        precondition(receipt.worldPoint(at: tap, revision: replacement) == nil,
                     "new source revision cannot activate old pixels")
        receipt.record(revision: replacement, scale: 4, offset: .zero)
        near(receipt.worldPoint(at: tap, revision: replacement)!.x, 35, "replacement becomes clickable after accepted frame")
        precondition(receipt.worldPoint(at: tap, revision: revision) == nil)
        receipt.record(revision: replacement, scale: .nan, offset: .zero)
        precondition(receipt.worldPoint(at: tap, revision: replacement) == nil, "invalid receipt fails closed")
        let resident = UUID(), nextResident = UUID()
        receipt.record(revision: revision, scale: 2, offset: CGPoint(x: 100, y: 200), contentRevision: resident)
        precondition(receipt.worldPoint(at: tap, revision: revision, contentRevision: resident) == visiblePoint,
                     "resident content uses its accepted camera without changing the layout")
        precondition(receipt.worldPoint(at: tap, revision: revision, contentRevision: nextResident) == nil,
                     "pending content cannot borrow the last presented tile frame")
        precondition(receipt.worldPoint(at: tap, revision: revision) == nil,
                     "a legacy caller cannot erase the accepted content identity")
        receipt.record(revision: revision, scale: 2, offset: CGPoint(x: 100, y: 200), contentRevision: nextResident)
        precondition(receipt.worldPoint(at: tap, revision: revision, contentRevision: resident) == nil)
        precondition(receipt.worldPoint(at: tap, revision: revision, contentRevision: nextResident) == visiblePoint)
        let size = CGSize(width: 800, height: 600)
        let c = AtlasCamera()
        // The pointer may start anywhere; translation never contains its origin.
        let origin = CGPoint(x: 100, y: 200)
        c.drag(location: CGPoint(x: 105, y: 207), start: origin, now: 1)
        c.drag(location: CGPoint(x: 110, y: 212), start: origin, now: 1.01)
        near(c.offsetX, 10, "cumulative non-origin drag")
        near(c.offsetY, 12, "vertical drag")
        c.tick(now: 1.02, viewport: size)
        c.tick(now: 1.04, viewport: size)
        near(c.offsetX, 10, "no inertia while dragging")
        c.endPan(now: 1.04)
        c.tick(now: 1.06, viewport: size)
        precondition(c.offsetX > 10, "release must glide")
        c.drag(translation: CGSize(width: 2, height: 0), now: 1.07)
        let interrupted = c.offsetX
        c.tick(now: 1.09, viewport: size)
        near(c.offsetX, interrupted, "new gesture interrupts old glide")
        c.endPan(now: 1.3)
        precondition(!c.isAnimating, "stationary release does not fling")

        let anchor = CGPoint(x: 173, y: 419)
        let world = c.worldPoint(at: anchor)
        c.steerZoom(by: 4, at: anchor)
        for i in 0...300 { c.tick(now: 2 + Double(i) / 120, viewport: size) }
        near(c.project(world).x, anchor.x, "zoom x anchor")
        near(c.project(world).y, anchor.y, "zoom y anchor")
        near(c.scale, c.targetScale, "zoom exact endpoint")
        precondition(!c.isAnimating, "completed camera pauses redraw")

        let beforeScroll = CGPoint(x: c.offsetX, y: c.offsetY)
        c.scroll(dx: 8, dy: -13)
        near(c.offsetX, beforeScroll.x + 8, "native scroll x")
        near(c.offsetY, beforeScroll.y - 13, "native scroll y")
        let scrollX = c.offsetX
        c.tick(now: 10, viewport: size)
        near(c.offsetX, scrollX, "native scroll does not get a second inertia")
        let originalScale = c.scale
        c.steerZoom(by: .nan, at: anchor)
        near(c.scale, originalScale, "nonfinite input ignored")
        c.reducedMotion = true
        c.steerZoom(by: 2, at: anchor)
        near(c.scale, originalScale * 2, "reduced motion direct zoom")
        precondition(!c.isAnimating, "reduced motion no flight")
        c.reducedMotion = false
        let immediateWorld = c.worldPoint(at: anchor)
        c.steerZoom(by: 1.2, at: anchor, immediate: true)
        near(c.project(immediateWorld).x, anchor.x, "pinch x anchor")
        near(c.project(immediateWorld).y, anchor.y, "pinch y anchor")
        precondition(!c.isAnimating, "native pinch needs no second animation")

        // The analytic glide must agree at 60 Hz and 120 Hz.
        func glide(_ rate: Int) -> Double {
            let camera = AtlasCamera()
            camera.drag(translation: .zero, now: 1)
            camera.drag(translation: CGSize(width: 10, height: 0), now: 1.01)
            camera.endPan(now: 1.01)
            for i in 1...rate { camera.tick(now: 1.01 + Double(i) / Double(rate), viewport: size) }
            return camera.offsetX
        }
        near(glide(60), glide(120), "refresh-independent inertia")

        let launch = AtlasCamera()
        let bounds = CGRect(x: 100, y: 200, width: 1600, height: 1200)
        precondition(!launch.fit(bounds: bounds, viewport: .zero), "zero layout must request retry")
        near(launch.scale, 0.2, "unlaid-out viewport does not change camera")
        precondition(launch.fit(bounds: bounds, viewport: size), "first usable layout fits")
        near(launch.project(CGPoint(x: bounds.midX, y: bounds.midY)).x, 400, "initial fit centers x")
        near(launch.project(CGPoint(x: bounds.midX, y: bounds.midY)).y, 300, "initial fit centers y")
        near(launch.scale, 0.48, "initial fit contains complete bounds")

        let fast = AtlasCamera()
        fast.drag(translation: .zero, now: 1)
        fast.drag(translation: CGSize(width: 150, height: 50), now: 1.0001)
        near(fast.offsetX, 150, "fast direct drag stays exact")
        near(fast.offsetY, 50, "fast direct vertical drag stays exact")
        precondition(hypot(fast.panVelocity.x, fast.panVelocity.y) <= 2400.000001,
                     "near-simultaneous input cannot produce an unbounded fling")
        fast.endPan(now: 1.0001)
        for i in 1...600 { fast.tick(now: 1.0001 + Double(i) / 60, viewport: size) }
        precondition(hypot(fast.offsetX - 150, fast.offsetY - 50) <= 400.000001,
                     "release glide stays within 400 points")
        precondition(!fast.isAnimating, "bounded fling settles")
        let wheel = AtlasCamera()
        let wheelAnchor = CGPoint(x: 271, y: 182)
        let wheelWorld = wheel.worldPoint(at: wheelAnchor)
        let initialScale = wheel.scale
        wheel.steerWheelZoom(delta: 12, precise: false, at: wheelAnchor)
        precondition(wheel.isAnimating, "plain wheel input starts eased zoom")
        near(wheel.scale, initialScale, "wheel does not jump immediately")
        for i in 0...300 { wheel.tick(now: 20 + Double(i) / 120, viewport: size) }
        precondition(wheel.scale > initialScale, "positive wheel input zooms in")
        near(wheel.project(wheelWorld).x, wheelAnchor.x, "wheel anchor x")
        near(wheel.project(wheelWorld).y, wheelAnchor.y, "wheel anchor y")
        near(AtlasCamera.wheelZoomFactor(delta: 0), 1, "zero wheel no zoom")
        near(AtlasCamera.wheelZoomFactor(delta: .nan), 1, "invalid wheel ignored")
        precondition(AtlasCamera.wheelZoomFactor(delta: -12) < 1, "negative wheel zooms out")
        precondition(AtlasCamera.wheelZoomFactor(delta: 10000) < 1.42, "single wheel event bounded")
        precondition(!wheel.isAnimating, "wheel settles into idle")
        near(AtlasCamera.wheelZoomFactor(delta: 12, precise: true), exp(0.012), "precise pixel gain")
        near(AtlasCamera.wheelZoomFactor(delta: 12), exp(0.036), "coarse line gain")
        precondition(AtlasCamera.wheelZoomFactor(delta: 10000) < 1.041, "accelerated event gains at most 4.1 percent")
        let burst = AtlasCamera()
        let burstWorld = burst.worldPoint(at: wheelAnchor), burstStart = burst.scale
        for _ in 0..<1000 { burst.steerWheelZoom(delta: 120, precise: false, at: wheelAnchor) }
        precondition(burst.targetScale / burst.scale <= exp(0.12) + 1e-12,
                     "coalesced wheel burst cannot accumulate an unbounded target")
        near(burst.scale, burstStart, "burst remains eased")
        for i in 0...300 { burst.tick(now: 30 + Double(i) / 120, viewport: size) }
        precondition(burst.scale / burstStart <= 1.128, "burst release travels at most 12.8 percent")
        near(burst.project(burstWorld).x, wheelAnchor.x, "bounded burst anchor x")
        near(burst.project(burstWorld).y, wheelAnchor.y, "bounded burst anchor y")
        for _ in 0..<1000 { burst.steerWheelZoom(delta: -120, precise: true, at: wheelAnchor) }
        precondition(burst.targetScale / burst.scale >= exp(-0.12) - 1e-12, "outward backlog is bounded too")
        burst.steerWheelZoom(delta: 1, precise: false, at: wheelAnchor)
        precondition(burst.targetScale > burst.scale, "reversal immediately discards outward backlog")
        burst.steerWheelZoom(delta: -1, precise: false, at: wheelAnchor)
        precondition(burst.targetScale < burst.scale, "reverse again discards inward backlog")
        let validTarget = burst.targetScale
        burst.steerWheelZoom(delta: .infinity, precise: true, at: wheelAnchor)
        burst.steerWheelZoom(delta: 0, precise: true, at: wheelAnchor)
        near(burst.targetScale, validTarget, "invalid and zero wheel input preserve target")
        let dense = AtlasCamera()
        dense.fillsViewport = true
        dense.fit(bounds: CGRect(x: 0, y: 0, width: 1000, height: 1000), viewport: size)
        near(dense.scale, 0.8, "dense initial view covers viewport")
        dense.steerZoom(by: 0.001, at: CGPoint(x: 400, y: 300), immediate: true)
        near(dense.scale, 0.8, "cannot zoom out into empty outer space")
        dense.drag(translation: CGSize(width: 10000, height: -10000), now: 100)
        precondition(dense.offsetX <= 0 && dense.offsetX + 1000 * dense.scale >= 800,
                     "dense pan keeps horizontal content coverage")
        precondition(dense.offsetY <= 0 && dense.offsetY + 1000 * dense.scale >= 600,
                     "dense pan keeps vertical content coverage")
        dense.endPan(now: 100)
        dense.updateViewport(CGSize(width: 1200, height: 700))
        precondition(dense.scale >= 1.2, "resize retains filled viewport")
        dense.fit(bounds: CGRect(x: 0, y: 0, width: 1000, height: 1000), viewport: size)
        dense.steerZoom(by: 2, at: CGPoint(x: 400, y: 300), immediate: true)
        dense.steerZoom(by: 0.5, at: CGPoint(x: 400, y: 300))
        dense.updateViewport(CGSize(width: 1200, height: 700))
        for i in 0...300 { dense.tick(now: 110 + Double(i) / 120, viewport: size) }
        precondition(dense.scale >= 1.2, "resize clamps an in-flight zoom-out destination")
        let project = CGRect(x: 0, y: 0, width: 10000, height: 10000)
        let destination = CGRect(x: 4200, y: 3100, width: 200, height: 400)
        func flightCamera() -> AtlasCamera {
            let result = AtlasCamera(); result.fit(bounds: project, viewport: size); return result
        }
        func settle(_ camera: AtlasCamera, start: Double = 200) {
            for i in 0...900 { camera.tick(now: start + Double(i) / 120, viewport: size) }
            precondition(!camera.isAnimating, "focus must converge and pause redraw")
        }
        let flight = flightCamera()
        let startScale = flight.scale, startX = flight.offsetX
        precondition(flight.focus(bounds: destination, viewport: size))
        precondition(flight.contentBounds == project, "focus preserves project pan bounds")
        near(flight.scale, startScale, "focus does not teleport scale")
        near(flight.offsetX, startX, "focus does not teleport offset")
        precondition(flight.isAnimating)
        settle(flight)
        near(flight.scale, 1.32, "focus padded target scale")
        near(flight.project(CGPoint(x: destination.midX, y: destination.midY)).x, 400, "focus center x")
        near(flight.project(CGPoint(x: destination.midX, y: destination.midY)).y, 300, "focus center y")
        let reduced = flightCamera(); reduced.reducedMotion = true
        precondition(reduced.focus(bounds: destination, viewport: size))
        near(reduced.scale, flight.scale, "reduced motion same endpoint")
        near(reduced.offsetX, flight.offsetX, "reduced motion same center")
        precondition(!reduced.isAnimating && reduced.contentBounds == project)
        for mode in 0..<3 {
            let interrupted = flightCamera(); interrupted.focus(bounds: destination, viewport: size)
            interrupted.tick(now: 1, viewport: size); interrupted.tick(now: 1.05, viewport: size)
            let before = CGPoint(x: interrupted.offsetX, y: interrupted.offsetY)
            if mode == 0 {
                let anchor = CGPoint(x: 237, y: 139), world = interrupted.worldPoint(at: CGPoint(x: 237, y: 139))
                interrupted.steerWheelZoom(delta: 12, precise: false, at: anchor)
                settle(interrupted)
                near(interrupted.project(world).x, anchor.x, "wheel cancels focus and anchors x")
                near(interrupted.project(world).y, anchor.y, "wheel cancels focus and anchors y")
            } else {
                if mode == 1 { interrupted.drag(translation: CGSize(width: 7, height: 9), now: 2); interrupted.endPan(now: 2.3) }
                else { interrupted.scroll(dx: 7, dy: 9) }
                settle(interrupted)
                near(interrupted.offsetX, before.x + 7, "pan cancels flight x")
                near(interrupted.offsetY, before.y + 9, "pan cancels flight y")
            }
            precondition(interrupted.contentBounds == project)
        }
        let invalid = flightCamera()
        let invalidScale = invalid.scale, invalidX = invalid.offsetX
        for box in [CGRect.zero, CGRect(x: Double.nan, y: 0, width: 1, height: 1), CGRect(x: 0, y: 0, width: Double.infinity, height: 1)] {
            precondition(!invalid.focus(bounds: box, viewport: size))
        }
        precondition(!invalid.focus(bounds: destination, viewport: .zero))
        near(invalid.scale, invalidScale, "invalid focus leaves scale")
        near(invalid.offsetX, invalidX, "invalid focus leaves position")
        precondition(!invalid.isAnimating && invalid.contentBounds == project)
        for edge in [CGRect(x: 0, y: 0, width: 100, height: 100), CGRect(x: 9900, y: 9900, width: 100, height: 100)] {
            let bounded = AtlasCamera(); bounded.fillsViewport = true
            bounded.fit(bounds: project, viewport: size)
            precondition(bounded.focus(bounds: edge, viewport: size)); settle(bounded)
            precondition(bounded.contentBounds == project)
            precondition(bounded.offsetX <= 0 && bounded.offsetY <= 0)
            precondition(bounded.offsetX + project.width * bounded.scale >= size.width && bounded.offsetY + project.height * bounded.scale >= size.height)
        }
        let resizedFlight = AtlasCamera(); resizedFlight.fillsViewport = true
        resizedFlight.fit(bounds: project, viewport: size)
        resizedFlight.focus(bounds: CGRect(x: 0, y: 0, width: 100, height: 100), viewport: size)
        resizedFlight.tick(now: 1, viewport: size); resizedFlight.tick(now: 1.05, viewport: size)
        let enlarged = CGSize(width: 1400, height: 1000)
        resizedFlight.updateViewport(enlarged)
        for i in 0...900 { resizedFlight.tick(now: 2 + Double(i) / 120, viewport: enlarged) }
        precondition(!resizedFlight.isAnimating, "edge focus must settle after viewport resize")
        precondition(resizedFlight.offsetX + project.width * resizedFlight.scale >= enlarged.width &&
                     resizedFlight.offsetY + project.height * resizedFlight.scale >= enlarged.height)
        precondition(resizedFlight.contentBounds == project)
        let map = AtlasCamera(), layout = UUID()
        map.bindNavigation(to: layout); map.reducedMotion = true
        let window = CGSize(width: 640, height: 480)
        _ = map.fit(bounds: CGRect(x: 0, y: 0, width: 320, height: 320), viewport: window)
        let zoom = map.scale, seed = map.presentationCenter(revision: layout)!
        precondition(!map.navigateCenter(CGPoint(x: 900, y: 1500), viewport: window, revision: UUID()))
        precondition(map.navigateCenter(CGPoint(x: 900, y: 1500), viewport: window, revision: layout))
        near(map.scale, zoom, "keyboard parcel navigation preserves zoom")
        near(map.presentationCenter(revision: layout)!.y, 1500, "keyboard destination")
        precondition(map.goBack(viewport: window, revision: layout))
        near(map.presentationCenter(revision: layout)!.x, seed.x, "keyboard Back restores camera")
        navigationHistory()
        print("AtlasCamera: \(count) numeric assertions plus lifecycle checks passed")
    }

    static func navigationHistory() {
        let size = CGSize(width: 800, height: 600)
        let project = CGRect(x: 0, y: 0, width: 10000, height: 10000)
        let a = CGRect(x: 4200, y: 3100, width: 200, height: 400)
        let b = CGRect(x: 1200, y: 1400, width: 200, height: 200)
        let c = CGRect(x: 6200, y: 5400, width: 300, height: 200)
        let revision = UUID()
        func camera(reduced: Bool = true) -> AtlasCamera {
            let result = AtlasCamera(); result.reducedMotion = reduced
            result.bindNavigation(to: revision)
            precondition(result.fit(bounds: project, viewport: size))
            return result
        }
        func position(_ camera: AtlasCamera, _ viewport: CGSize) -> (scale: Double, center: CGPoint) {
            (camera.scale, camera.worldPoint(at: CGPoint(x: viewport.width / 2, y: viewport.height / 2)))
        }
        func same(_ camera: AtlasCamera, _ expected: (scale: Double, center: CGPoint),
                  _ viewport: CGSize, _ label: String) {
            let actual = position(camera, viewport)
            near(actual.scale, expected.scale, "\(label) scale")
            near(actual.center.x, expected.center.x, "\(label) world center x")
            near(actual.center.y, expected.center.y, "\(label) world center y")
        }
        func settle(_ camera: AtlasCamera, _ viewport: CGSize) {
            for i in 0...900 { camera.tick(now: 2000 + Double(i) / 120, viewport: viewport) }
            precondition(!camera.isAnimating, "history flight must settle and stop redraw")
        }
        let history = camera()
        let initial = position(history, size)
        precondition(!history.canGoBack(revision: revision) && !history.canGoForward(revision: revision))
        precondition(history.navigateFocus(bounds: a, viewport: size, revision: revision))
        let atA = position(history, size)
        for _ in 0..<20 { precondition(history.navigateFocus(bounds: a, viewport: size, revision: revision)) }
        precondition(history.retainedNavigationCount == 1, "repeated focus flooded history")
        precondition(history.navigateFocus(bounds: b, viewport: size, revision: revision))
        let atB = position(history, size)
        precondition(history.goBack(viewport: size, revision: revision))
        same(history, atA, size, "Back returns to A")
        precondition(!history.isAnimating, "reduced-motion history must restore directly")
        precondition(history.goForward(viewport: size, revision: revision))
        same(history, atB, size, "Forward returns to B")
        precondition(history.goBack(viewport: size, revision: revision))
        precondition(history.navigateFocus(bounds: c, viewport: size, revision: revision))
        let atC = position(history, size)
        precondition(!history.canGoForward(revision: revision), "new focus did not discard old Forward branch")
        precondition(history.goBack(viewport: size, revision: revision)); same(history, atA, size, "branch keeps A")
        precondition(history.goBack(viewport: size, revision: revision)); same(history, initial, size, "branch keeps project")
        precondition(!history.goBack(viewport: size, revision: revision), "Back escaped oldest entry")
        precondition(history.navigateFit(bounds: project, viewport: size, revision: revision))
        precondition(history.retainedNavigationCount == 2 && history.canGoForward(revision: revision),
                     "fitting the current project view added a duplicate or discarded Forward")
        precondition(history.goForward(viewport: size, revision: revision)); same(history, atA, size, "branch Forward A")
        precondition(history.goForward(viewport: size, revision: revision)); same(history, atC, size, "branch Forward C")
        precondition(!history.goForward(viewport: size, revision: revision))
        precondition(history.navigateFit(bounds: project, viewport: size, revision: revision))
        same(history, initial, size, "explicit Fit atlas")
        precondition(history.goBack(viewport: size, revision: revision)); same(history, atC, size, "Fit is reversible")

        let explored = camera()
        explored.navigateFocus(bounds: a, viewport: size, revision: revision)
        explored.navigateFocus(bounds: b, viewport: size, revision: revision)
        for _ in 0..<100 {
            explored.scroll(dx: 1, dy: -2)
            explored.steerWheelZoom(delta: 0.1, precise: true, at: CGPoint(x: 250, y: 170))
        }
        explored.drag(translation: .zero, now: 1)
        explored.drag(translation: CGSize(width: 20, height: 30), now: 1.05)
        explored.endPan(now: 2)
        let resized = CGSize(width: 1100, height: 900)
        explored.updateViewport(resized)
        let manual = position(explored, resized)
        precondition(explored.retainedNavigationCount == 2, "pan, zoom or resize flooded history")
        precondition(explored.goBack(viewport: resized, revision: revision))
        same(explored, atA, resized, "resized Back preserves saved world center")
        precondition(explored.goForward(viewport: resized, revision: revision))
        same(explored, manual, resized, "Forward restores the manually explored view")

        let dense = camera(); dense.fillsViewport = true
        dense.fit(bounds: CGRect(x: 0, y: 0, width: 1000, height: 1000), viewport: size)
        dense.navigateFocus(bounds: CGRect(x: 0, y: 0, width: 100, height: 100), viewport: size, revision: revision)
        dense.navigateFocus(bounds: CGRect(x: 400, y: 500, width: 400, height: 300), viewport: size, revision: revision)
        let enlarged = CGSize(width: 6000, height: 4000)
        dense.updateViewport(enlarged)
        precondition(dense.goBack(viewport: enlarged, revision: revision))
        precondition(dense.scale >= 6 && dense.offsetX <= 0 && dense.offsetY <= 0,
                     "history restore ignored the resized viewport's minimum scale")
        precondition(dense.offsetX + 1000 * dense.scale >= enlarged.width &&
                     dense.offsetY + 1000 * dense.scale >= enlarged.height,
                     "restoring an edge location exposed space outside the atlas")

        let invalid = camera()
        invalid.navigateFocus(bounds: a, viewport: size, revision: revision)
        let before = position(invalid, size), retained = invalid.retainedNavigationCount
        for bounds in [CGRect.zero, CGRect(x: Double.nan, y: 0, width: 1, height: 1),
                       CGRect(x: Double.greatestFiniteMagnitude, y: 0, width: Double.greatestFiniteMagnitude, height: 1)] {
            precondition(!invalid.navigateFocus(bounds: bounds, viewport: size, revision: revision))
            precondition(!invalid.navigateFit(bounds: bounds, viewport: size, revision: revision))
        }
        for viewport in [CGSize.zero, CGSize(width: Double.infinity, height: 600)] {
            precondition(!invalid.goBack(viewport: viewport, revision: revision))
            precondition(!invalid.navigateFocus(bounds: b, viewport: viewport, revision: revision))
        }
        same(invalid, before, size, "invalid navigation is atomic")
        precondition(invalid.retainedNavigationCount == retained && invalid.canGoBack(revision: revision))
        let replacement = UUID()
        let refreshed = camera()
        refreshed.navigateFocus(bounds: a, viewport: size, revision: revision)
        let atRefreshA = position(refreshed, size)
        refreshed.navigateFocus(bounds: b, viewport: size, revision: revision)
        let atRefreshB = position(refreshed, size), refreshHistory = refreshed.retainedNavigationCount
        refreshed.contentBounds = project.union(CGRect(x: 10_032, y: 0, width: 500, height: 500))
        refreshed.bindNavigation(to: replacement, preservingHistory: true)
        same(refreshed, atRefreshB, size, "same-coordinate refresh preserves the current view")
        precondition(refreshed.retainedNavigationCount == refreshHistory && refreshed.canGoBack(revision: replacement))
        precondition(!refreshed.goBack(viewport: size, revision: revision)
            && !refreshed.navigateFocus(bounds: c, viewport: size, revision: revision),
            "queued old-layout navigation remains revoked even when its coordinates survive")
        precondition(refreshed.goBack(viewport: size, revision: replacement))
        same(refreshed, atRefreshA, size, "history survives compatible refresh")
        precondition(refreshed.goForward(viewport: size, revision: replacement))
        same(refreshed, atRefreshB, size, "forward history survives compatible refresh")
        refreshed.updateViewport(size)
        precondition(refreshed.navigateFocus(bounds: c, revision: replacement),
            "new-file navigation uses the last native viewport without changing selection")
        invalid.bindNavigation(to: replacement)
        precondition(invalid.retainedNavigationCount == 0 && !invalid.canGoBack(revision: revision)
            && !invalid.canGoForward(revision: replacement), "layout replacement retained stale locations")
        precondition(!invalid.goBack(viewport: size, revision: revision))
        precondition(!invalid.navigateFocus(bounds: b, viewport: size, revision: revision))
        precondition(!invalid.navigateFit(bounds: project, viewport: size, revision: revision))
        same(invalid, before, size, "stale atlas callback cannot move the new layout")
        precondition(invalid.navigateFocus(bounds: b, viewport: size, revision: replacement))
        invalid.bindNavigation(to: replacement)
        precondition(invalid.retainedNavigationCount == 1, "rebinding the same layout erased history")
        let oldGesture = camera()
        oldGesture.drag(translation: CGSize(width: 100, height: 40), now: 1)
        oldGesture.bindNavigation(to: replacement)
        precondition(!oldGesture.isDragging && !oldGesture.isAnimating, "layout replacement retained an old gesture")
        let rebasedX = oldGesture.offsetX
        oldGesture.drag(translation: CGSize(width: 3, height: 0), now: 2)
        near(oldGesture.offsetX, rebasedX + 3, "new layout starts a fresh drag translation")
        oldGesture.endPan(now: 3)

        let animated = camera(reduced: false)
        animated.navigateFocus(bounds: a, viewport: size, revision: revision)
        animated.navigateFocus(bounds: b, viewport: size, revision: revision)
        precondition(animated.retainedNavigationCount == 2, "in-flight retargeting lost intentional endpoints")
        precondition(animated.goBack(viewport: size, revision: revision))
        settle(animated, size); same(animated, atA, size, "Back interrupts a flight at its semantic endpoint")
        precondition(animated.goForward(viewport: size, revision: revision))
        animated.tick(now: 1000, viewport: size); animated.tick(now: 1000.05, viewport: size)
        animated.scroll(dx: 7, dy: 9)
        let interrupted = position(animated, size)
        settle(animated, size); same(animated, interrupted, size, "direct input cancels history flight")
        precondition(animated.goBack(viewport: size, revision: revision)); settle(animated, size)
        precondition(animated.goForward(viewport: size, revision: revision)); settle(animated, size)
        same(animated, interrupted, size, "Forward restores the interrupted view")
        animated.drag(translation: .zero, now: 3000)
        animated.drag(translation: CGSize(width: 10, height: 0), now: 3000.01)
        let dragX = animated.offsetX
        precondition(animated.goBack(viewport: size, revision: revision))
        animated.drag(translation: CGSize(width: 12, height: 0), now: 3000.02)
        animated.tick(now: 3000.03, viewport: size)
        near(animated.offsetX, dragX + 2, "continued drag cancels keyboard history without duplicating translation")
        animated.endPan(now: 3001)
        precondition(!animated.isAnimating)

        let bounded = camera()
        for index in 0..<150 {
            precondition(bounded.navigateFocus(bounds: CGRect(x: Double(index) * 30, y: Double(index) * 11, width: 80, height: 80),
                viewport: size, revision: revision))
        }
        precondition(bounded.retainedNavigationCount == 128, "history exceeded its shared bound")
        for _ in 0..<128 { precondition(bounded.goBack(viewport: size, revision: revision)) }
        precondition(!bounded.goBack(viewport: size, revision: revision) && bounded.retainedNavigationCount == 128)
        for _ in 0..<128 { precondition(bounded.goForward(viewport: size, revision: revision)) }
        precondition(!bounded.goForward(viewport: size, revision: revision) && bounded.retainedNavigationCount == 128)
        let independent = camera()
        precondition(!independent.canGoBack(revision: revision) && independent.retainedNavigationCount == 0,
                     "another camera borrowed history from the same layout UUID")
    }
}
