pragma ComponentBehavior: Bound
import QtQuick
import "." as Shared

QtObject {
    id: controller
    required property real measured
    required property real limit
    property bool animate: false
    property bool frozen: false
    property string traceName: ""
    property Item traceItem
    readonly property int desired: Math.min(Math.floor(limit),
        Number.isFinite(measured) ? Math.ceil(measured) : 0)
    property int target: 0
    property int lastValidHeight: 0
    property real value: 0
    readonly property int pixels: Math.max(0, Math.min(limit, Math.round(value)))

    function commit(immediate: bool): void {
        if (frozen)
            return;
        if (desired <= 0) {
            if (immediate && limit > 0 && lastValidHeight > 0) {
                resize.stop();
                target = Math.min(limit, lastValidHeight);
                value = target;
            }
            return;
        }
        if (!immediate && desired === target && (resize.running || Math.round(value) === target))
            return;
        resize.stop();
        if (target !== desired && traceName)
            Shared.PopupMotion.trace(traceName, "height-target " + pixels + " -> " + desired);
        target = desired;
        lastValidHeight = desired;
        if (!immediate && animate && value > 0 && Math.round(value) !== target && resize.duration > 0) {
            // The animation samples the current property value each time it starts.
            resize.to = target;
            resize.start();
        } else {
            value = target;
        }
    }

    function synchronize(): void { commit(false); }
    onDesiredChanged: Qt.callLater(synchronize)
    onFrozenChanged: {
        if (frozen)
            resize.stop();
        else
            Qt.callLater(synchronize);
    }

    property Connections traceWindow: Connections {
        target: Shared.PopupMotion.tracing && controller.traceName && controller.resize.running
            ? controller.traceItem?.Window.window : null
        function onFrameSwapped() {
            Shared.PopupMotion.trace(controller.traceName, "height-frame " + controller.pixels);
        }
    }

    property NumberAnimation resize: NumberAnimation {
        target: controller
        property: "value"
        duration: Shared.PopupMotion.duration("height")
        easing.type: Easing.OutCubic
        onFinished: if (controller.traceName)
            Shared.PopupMotion.trace(controller.traceName, "height-settled " + controller.pixels)
    }
}
