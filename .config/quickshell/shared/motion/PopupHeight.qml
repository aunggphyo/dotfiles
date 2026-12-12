pragma ComponentBehavior: Bound
import QtQuick
import "." as Shared

QtObject {
    required property real measured
    required property real limit
    property bool frozen: false
    property string traceName: ""
    readonly property int desired: Math.min(Math.floor(limit),
        Number.isFinite(measured) ? Math.ceil(measured) : 0)
    property int pixels: 0
    readonly property bool ready: desired > 0 && pixels === desired

    // Commit only complete measurements. Ignore transient zeroes during model
    // replacement and retain the last allocation until the exit has finished.
    function commit(): void {
        if (frozen || desired <= 0 || pixels === desired)
            return;
        if (traceName)
            Shared.PopupMotion.trace(traceName, "height-target " + pixels + " -> " + desired);
        pixels = desired;
    }

    onDesiredChanged: Qt.callLater(commit)
    onFrozenChanged: if (!frozen) Qt.callLater(commit)
}
