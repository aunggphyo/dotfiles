pragma ComponentBehavior: Bound
import QtQuick
import "." as Shared

QtObject {
    id: motion
    required property bool opened
    property Item traceItem
    property string traceName: ""
    property bool tracedFirstFrame: false
    property string kind: "spotlight"
    property int direction: -1
    readonly property var tokens: Shared.PopupMotion.tokens
    readonly property bool spotlight: kind === "spotlight" || kind === "cleanup"
    readonly property bool dropdown: kind === "dropdown"
    readonly property real enterScale: spotlight ? (tokens.spotlightEnterScale ?? 1) : 1
    readonly property real exitScale: spotlight ? (tokens.spotlightExitScale ?? 1) : 1
    readonly property real enterOffset: direction * (spotlight ? 0 : dropdown
        ? (tokens.dropdownOffset ?? 0) : (tokens.popupEnterOffset ?? 0))
    readonly property real exitOffset: direction * (spotlight ? 0 : dropdown
        ? (tokens.dropdownOffset ?? 0) : (tokens.popupExitOffset ?? 0))

    property real opacity: 0
    property real scale: 1
    property real offset: 0
    property bool mapped: false
    signal settled(bool open)

    function retarget() {
        animation.stop();
        if (opened) {
            tracedFirstFrame = false;
            if (traceName)
                Shared.PopupMotion.trace(traceName, "request");
        }
        if (opened && !mapped) {
            scale = enterScale;
            offset = enterOffset;
            mapped = true;
            if (traceName) Shared.PopupMotion.trace(traceName, "map-requested");
        }
        if (!mapped)
            return;

        const duration = Shared.PopupMotion.duration(kind + (opened ? "Enter" : "Exit"));
        const endOpacity = opened ? 1 : 0;
        const endScale = opened ? 1 : exitScale;
        const endOffset = opened ? 0 : exitOffset;
        if (!duration || (opacity === endOpacity && scale === endScale && offset === endOffset)) {
            opacity = endOpacity;
            scale = endScale;
            offset = endOffset;
            finish();
            return;
        }
        fade.to = endOpacity;
        zoom.to = endScale;
        slide.to = endOffset;
        fade.duration = zoom.duration = slide.duration = duration;
        fade.easing.type = zoom.easing.type = slide.easing.type = opened ? Easing.OutCubic : Easing.InCubic;
        animation.start();
    }

    function finish() {
        mapped = opened;
        if (traceName)
            Shared.PopupMotion.trace(traceName, opened ? "enter-complete" : "exit-complete");
        settled(opened);
    }

    property Connections traceWindow: Connections {
        target: Shared.PopupMotion.tracing && motion.traceName ? motion.traceItem?.Window.window : null
        function onActiveChanged() {
            if (target.active && motion.opened)
                Shared.PopupMotion.trace(motion.traceName, "focus");
        }
        function onFrameSwapped() {
            if (!motion.mapped || motion.opacity <= 0)
                return;
            if (motion.opened && !motion.tracedFirstFrame) {
                motion.tracedFirstFrame = true;
                Shared.PopupMotion.trace(motion.traceName, "first-buffer");
            }
            if (motion.animation.running)
                Shared.PopupMotion.trace(motion.traceName, "frame");
        }
    }

    onOpenedChanged: retarget()
    Component.onCompleted: if (opened && !mapped) retarget()

    property ParallelAnimation animation: ParallelAnimation {
        NumberAnimation { id: fade; target: motion; property: "opacity" }
        NumberAnimation { id: zoom; target: motion; property: "scale" }
        NumberAnimation { id: slide; target: motion; property: "offset" }
        onFinished: motion.finish()
    }
}
