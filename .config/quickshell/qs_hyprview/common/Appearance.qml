import ".." as Shared
import QtQuick

QtObject {
    property Shared.PopupTheme popupTheme: Shared.PopupTheme {}
    readonly property var popup: popupTheme.values
    id: m3

    property color m3Primary: m3.popup.accent
    property color m3OnPrimary: m3.popup.surface

    property color m3PrimaryContainer: m3.popup.hover
    property color m3OnPrimaryContainer: m3.popup.hoverText

    property color m3Secondary: m3.popup.muted
    property color m3OnSecondary: m3.popup.surface

    property color m3SecondaryContainer: m3.popup.hover
    property color m3OnSecondaryContainer: m3.popup.text
}

