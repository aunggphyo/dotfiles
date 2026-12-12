pragma ComponentBehavior: Bound
import QtQuick
import "." as Shared

QtObject {
    id: motion
    required property bool opened
    property Item traceItem
    property string traceName: ""
    property bool presented: false
    // The theme and motion files load independently on a cold start.
    readonly property bool ready: Shared.PopupMotion.ready
    onReadyChanged: if (ready && opened && !mapped) retarget()
    readonly property bool enabled: Shared.PopupMotion.enabled
    onEnabledChanged: if (!enabled && animation.running) retarget()
    property string kind: "spotlight"
    property int direction: -1
    readonly property var tokens: Shared.PopupMotion.tokens
    readonly property bool spotlight: kind === "spotlight" || kind === "cleanup"
    readonly property bool dropdown: kind === "dropdown"
    readonly property real enterOffset: direction * (spotlight ? 0 : dropdown
        ? (tokens.dropdownOffset ?? 0) : (tokens.popupEnterOffset ?? 0))
    readonly property real exitOffset: direction * (spotlight ? 0 : dropdown
        ? (tokens.dropdownOffset ?? 0) : (tokens.popupExitOffset ?? 0))

    property real opacity: 0
    property real offset: 0
    property bool mapped: false
    signal settled(bool open)

    function retarget() {
        if (!ready) return;
        animation.stop();
        if (opened) {
            presented = false;
            if (traceName)
                Shared.PopupMotion.trace(traceName, "request");
        }
        if (opened && !mapped) {
            offset = enterOffset;
            mapped = true;
            if (traceName) Shared.PopupMotion.trace(traceName, "map-requested");
        }
        if (!mapped)
            return;

        const duration = Shared.PopupMotion.duration(kind + (opened ? "Enter" : "Exit"));
        const endOpacity = opened ? 1 : 0;
        const endOffset = opened ? 0 : exitOffset;
        if (!duration || opacity === endOpacity) {
            opacity = endOpacity;
            offset = endOffset;
            finish();
            return;
        }
        fade.to = endOpacity;
        slide.to = endOffset;
        // Reverse from the current sample, shortening partial journeys.
        fade.duration = slide.duration = Math.max(1, Math.round(duration * Math.abs(endOpacity - opacity)));
        fade.easing.type = slide.easing.type = opened
            ? Shared.PopupMotion.enterEasing : Shared.PopupMotion.exitEasing;
        animation.start();
    }

    function finish() {
        mapped = opened;
        if (traceName)
            Shared.PopupMotion.trace(traceName, opened ? "enter-complete" : "exit-complete");
        settled(opened);
    }

    property Connections traceWindow: Connections {
        target: Shared.PopupMotion.tracing && motion.mapped
            ? motion.traceItem?.Window.window : null
        function onActiveChanged() {
            if (target.active && motion.opened)
                Shared.PopupMotion.trace(motion.traceName, "focus");
        }
        function onFrameSwapped() {
            if (!motion.mapped || motion.opacity <= 0)
                return;
            if (motion.opened && !motion.presented) {
                motion.presented = true;
                Shared.PopupMotion.trace(motion.traceName, "first-buffer " +
                    motion.traceItem.width + "x" + motion.traceItem.height + " y=" + motion.traceItem.y);
            }
            if (motion.animation.running)
                Shared.PopupMotion.trace(motion.traceName, "frame");
        }
    }

    onOpenedChanged: retarget()
    Component.onCompleted: if (opened && !mapped) retarget()

    property ParallelAnimation animation: ParallelAnimation {
        NumberAnimation { id: fade; target: motion; property: "opacity" }
        NumberAnimation { id: slide; target: motion; property: "offset" }
        onFinished: motion.finish()
    }
}
