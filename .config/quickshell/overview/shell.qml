//@ pragma UseQApplication
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic

import "./modules/overview/"
import "./services/"
import "./common/"
import "./common/functions/"
import "./common/widgets/"

import QtQuick
import Quickshell
import Quickshell.Hyprland

ShellRoot {
    Overview {}

    Component.onCompleted: if (Quickshell.env("ARCH_OVERVIEW_OPEN") === "1")
        GlobalStates.overviewOpen = true
}
