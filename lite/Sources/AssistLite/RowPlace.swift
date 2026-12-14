import AppKit
import LiteCore
import SwiftUI

/// An empty view behind each row, to find the row under the pointer. AppKit knows where it is at any moment, however the list grew or scrolled.
struct RowPlace: NSViewRepresentable {
    var key: Key

    final class Place: NSView {
        var key: Key?
        /// Clicks are for the row.
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    func makeNSView(context: Context) -> Place { Place() }
    func updateNSView(_ view: Place, context: Context) { view.key = key }

    /// `point` is in the window. The part of a row that is scrolled out of the list does not count.
    @MainActor static func key(at point: NSPoint, in window: NSWindow) -> Key? {
        func find(in view: NSView) -> Key? {
            guard let place = view as? Place else { return view.subviews.lazy.compactMap(find).first }
            let point = place.convert(point, from: nil)
            // The visible part alone can be larger than the view.
            return place.bounds.contains(point) && place.visibleRect.contains(point) ? place.key : nil
        }
        return window.contentView.flatMap(find)
    }
}
