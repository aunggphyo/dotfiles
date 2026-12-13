pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic

Rectangle {
    id: panel

    property var target
    property string fontFamily
    property bool shifted: false
    property bool symbols: false
    readonly property real keyHeight: Math.max(28, Math.min(40, width / 18))
    readonly property real gap: 5
    readonly property real unit: (width - 24 - 9 * gap) / 10
    readonly property var rows: symbols
        ? ["1234567890".split(""), "!@#$%^&*()".split(""), ["-", "_", "=", "+", "[", "]", "{", "}", "\\", "|"], ["shift", ";", ":", "'", '"', ",", ".", "/", "backspace"], ["symbols", "`", "space", "?", "enter"]]
        : ["1234567890".split(""), "qwertyuiop".split(""), "asdfghjkl".split(""), ["shift", "z", "x", "c", "v", "b", "n", "m", "backspace"], ["symbols", "@", "space", ".", "enter"]]
    signal dismissed()
    signal accepted()

    height: 48 + 5 * keyHeight + 4 * gap + 12
    radius: Radius.lg
    color: EclipseColors.popup
    border.width: 1.5
    border.color: EclipseColors.outline

    function weight(key) {
        if (key === "space") return 4;
        if (key === "enter") return 2.5;
        if (key === "symbols" || key === "shift" || key === "backspace") return 1.5;
        return 1;
    }

    function character(key) {
        if (!shifted) return key;
        const alternate = {"1": "!", "2": "@", "3": "#", "4": "$", "5": "%", "6": "^", "7": "&", "8": "*", "9": "(", "0": ")",
                           "-": "_", "=": "+", "[": "{", "]": "}", "\\": "|", ";": ":", "'": '\"', ",": "<", ".": ">", "/": "?", "`": "~"};
        return alternate[key] || key.toUpperCase();
    }

    function label(key) {
        if (key === "space") return qsTr("Space");
        if (key === "symbols") return symbols ? "ABC" : "#+=";
        if (key === "shift") return "⇧";
        if (key === "backspace") return "⌫";
        if (key === "enter") return qsTr("Enter");
        return character(key);
    }

    function press(key) {
        if (key === "shift") { shifted = !shifted; return; }
        if (key === "symbols") { symbols = !symbols; return; }
        if (!target || target.readOnly) return;
        if (key === "enter") { accepted(); return; }
        let start = target.selectionStart;
        let end = target.selectionEnd;
        if (key === "backspace") {
            if (start !== end) {
                target.remove(start, end);
            } else if (target.cursorPosition > 0) {
                end = target.cursorPosition;
                start = end - 1;
                // Delete a full Unicode code point, including surrogate pairs.
                const code = target.text.charCodeAt(start);
                if (code >= 0xDC00 && code <= 0xDFFF && start > 0) start--;
                target.remove(start, end);
            }
        } else {
            const position = start !== end ? start : target.cursorPosition;
            if (start !== end) target.remove(start, end);
            target.insert(position, key === "space" ? " " : character(key));
            shifted = false;
        }
        target.forceActiveFocus();
    }

    onVisibleChanged: {
        shifted = false;
        symbols = false;
    }

    Text {
        x: 16
        y: 14
        text: qsTr("On-screen keyboard")
        font.family: panel.fontFamily
        font.pixelSize: 12
        font.weight: Font.DemiBold
        color: EclipseColors.accent
    }

    IconButton {
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: 6
        glyph: "chevron"
        text: qsTr("Hide keyboard")
        focusPolicy: Qt.NoFocus
        onClicked: panel.dismissed()
    }

    Column {
        x: 12
        y: 48
        width: parent.width - 24
        spacing: panel.gap

        Repeater {
            model: panel.rows
            delegate: Row {
                id: keyRow
                required property var modelData
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: panel.gap

                Repeater {
                    model: keyRow.modelData
                    delegate: Button {
                        id: keyButton
                        required property string modelData
                        objectName: "key-" + modelData
                        width: panel.unit * panel.weight(modelData) + panel.gap * (panel.weight(modelData) - 1)
                        height: panel.keyHeight
                        focusPolicy: Qt.NoFocus
                        hoverEnabled: true
                        autoRepeat: modelData === "backspace"
                        text: panel.label(modelData)
                        Accessible.name: modelData === "backspace" ? qsTr("Backspace")
                            : modelData === "shift" ? qsTr("Shift") : text
                        onClicked: panel.press(modelData)
                        background: Rectangle {
                            radius: Radius.sm
                            color: keyButton.down ? "#586171" : keyButton.hovered ? "#3b4250"
                                : keyButton.modelData === "enter" ? "#454d5c" : "#303440"
                            border.width: 1
                            border.color: keyButton.modelData === "shift" && panel.shifted
                                ? EclipseColors.accent : "#505561"
                        }
                        contentItem: Text {
                            text: keyButton.text
                            color: EclipseColors.text
                            font.family: panel.fontFamily
                            font.pixelSize: Math.round(Math.min(16, panel.keyHeight * 0.4))
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignHCenter
                            verticalAlignment: Text.AlignVCenter
                        }
                    }
                }
            }
        }
    }
}
