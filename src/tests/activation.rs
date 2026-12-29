use super::*;

#[test]
fn installer_activates_only_applied_configuration_for_the_current_hyprland_session() {
    for apply in [false, true] {
        for current_home in [false, true] {
            for active_session in [false, true] {
                let mut system = Fake::default();
                activate_desktop(
                    apply,
                    current_home,
                    active_session,
                    Path::new("/home/test user/.local/bin/arch"),
                    &mut system,
                )
                .unwrap();
                if apply && current_home && active_session {
                    assert_eq!(
                        system.commands,
                        vec![
                            (
                                "systemctl".into(),
                                vec!["--user".into(), "daemon-reload".into()],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "import-environment".into(),
                                    "WAYLAND_DISPLAY".into(),
                                    "HYPRLAND_INSTANCE_SIGNATURE".into(),
                                    "XDG_CURRENT_DESKTOP".into()
                                ],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "enable".into(),
                                    "arch-notify.service".into()
                                ],
                                None
                            ),
                            (
                                "systemctl".into(),
                                vec![
                                    "--user".into(),
                                    "restart".into(),
                                    "arch-notify.service".into()
                                ],
                                None
                            ),
                            ("hyprctl".into(), vec!["reload".into()], None),
                            (
                                "/home/test user/.local/bin/arch".into(),
                                vec!["waybarstartup".into(), "--restart".into()],
                                None
                            ),
                        ]
                    );
                } else {
                    assert!(system.commands.is_empty());
                }
            }
        }
    }
}

#[test]
fn failed_daemon_upgrade_reports_installed_files_and_keeps_waybar_from_restarting() {
    struct FailingService {
        calls: Vec<String>,
    }
    impl System for FailingService {
        fn which(&self, _: &str) -> bool {
            true
        }
        fn is_arch(&self) -> bool {
            true
        }
        fn is_root(&self) -> Result<bool> {
            Ok(false)
        }
        fn run(&mut self, command: &str, args: &[String], _: Option<&Path>) -> Result<()> {
            self.calls.push(format!("{command} {}", args.join(" ")));
            if args.iter().any(|s| s == "restart") {
                fail("service failed")
            } else {
                Ok(())
            }
        }
    }
    let mut system = FailingService { calls: vec![] };
    let error = activate_desktop(
        true,
        true,
        true,
        Path::new("/home/user/.local/bin/arch"),
        &mut system,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("Configuration was installed"));
    assert!(error.contains("notification service restart failed: service failed"));
    assert_eq!(system.calls.len(), 4);
    assert!(
        system
            .calls
            .last()
            .unwrap()
            .ends_with("restart arch-notify.service")
    );
}
