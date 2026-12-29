//! Native Rust/GTK lock screen, using compositor session locking and Linux PAM.
mod auth;
mod glass;
mod ui;
mod wayland;
use crate::common::{Result, fail, home, repo};
use gtk4::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    env,
    ffi::CString,
    fs,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Command,
    rc::Rc,
};
use zeroize::Zeroizing;

struct State {
    app: gtk4::Application,
    session: wayland::Session,
    user: String,
    assets: PathBuf,
    fingerprint: PathBuf,
    secure: Cell<bool>,
    busy: Cell<bool>,
    password_service: CString,
    password_directory: Option<CString>,
    views: RefCell<Vec<ui::View>>,
}
impl State {
    fn finish(&self, success: bool) {
        self.busy.set(false);
        if success && self.secure.get() {
            for view in self.views.borrow().iter() {
                view.busy(true);
            }
            self.session.unlock();
        } else {
            for view in self.views.borrow().iter() {
                view.busy(false);
                view.message.set_label("Try again");
                view.entry.grab_focus();
            }
        }
    }
    fn submit(self: &Rc<Self>, password: Zeroizing<Vec<u8>>) {
        if !self.secure.get() || self.busy.replace(true) {
            return;
        }
        for view in self.views.borrow().iter() {
            view.busy(true);
            view.message.set_label("");
        }
        let user = self.user.clone();
        let service = self.password_service.clone();
        let directory = self.password_directory.clone();
        let state = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let success = gio::spawn_blocking(move || {
                auth::authenticate(&user, Some(password), &service, directory.as_deref())
            })
            .await
            .unwrap_or(false);
            if let Some(state) = state.upgrade() {
                state.finish(success);
            }
        });
    }
    fn fingerprint(self: &Rc<Self>) {
        if !self.fingerprint.join("fingerprint").is_file() {
            return;
        }
        let Ok(directory) = CString::new(self.fingerprint.as_os_str().as_encoded_bytes()) else {
            return;
        };
        let user = self.user.clone();
        let state = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let success = gio::spawn_blocking(move || {
                auth::authenticate(&user, None, c"fingerprint", Some(&directory))
            })
            .await
            .unwrap_or(false);
            if success && let Some(state) = state.upgrade() {
                state.finish(true);
            }
        });
    }
}
fn config_root() -> Result<PathBuf> {
    Ok(env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or(home()?.join(".config")))
}
fn run() -> Result<()> {
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(crate::workflows::runtime::runtime()?.join("arch-session-lock.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    if crate::workflows::runtime::status("pgrep", &["-x", "hyprlock"]) {
        return Ok(());
    }
    // Resolve the real account independently of environment variables.
    let user = crate::workflows::runtime::output("id", &["-un"])?;
    let config = config_root()?;
    let development = env::current_exe()?.starts_with(repo().join("target"));
    let assets = if development {
        repo().join("assets/hyprlock")
    } else {
        config.join("hypr/lock-assets")
    };
    let fingerprint = if development {
        repo().join(".config/arch/lockscreen/pam")
    } else {
        config.join("arch/lockscreen/pam")
    };
    let app = gtk4::Application::builder()
        .application_id("org.arch.LockScreen")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let failed = Rc::new(Cell::new(false));
    let failure = failed.clone();
    type Hold = Rc<RefCell<Option<(Rc<State>, gio::ApplicationHoldGuard)>>>;
    let hold: Hold = Rc::new(RefCell::new(None));
    let active = hold.clone();
    app.connect_activate(move |app| {
        if active.borrow().is_some() {
            return;
        }
        let Some(session) = wayland::Session::new() else {
            failure.set(true);
            app.quit();
            return;
        };
        let state = Rc::new(State {
            app: app.clone(),
            session: session.clone(),
            user: user.clone(),
            assets: assets.clone(),
            fingerprint: fingerprint.clone(),
            secure: Cell::new(false),
            busy: Cell::new(false),
            password_service: c"login".into(),
            password_directory: None,
            views: RefCell::new(Vec::new()),
        });
        ui::style(&gtk4::gdk::Display::default().expect("GTK display"));
        let weak = Rc::downgrade(&state);
        session.monitor(move |monitor| {
            if let Some(state) = weak.upgrade() {
                let weak = Rc::downgrade(&state);
                let view = ui::View::new(
                    &state.app,
                    &state.assets,
                    &state.user,
                    Rc::new(move |password| {
                        if let Some(state) = weak.upgrade() {
                            state.submit(password);
                        }
                    }),
                );
                view.busy(state.busy.get());
                state.session.assign(&view.window, &monitor);
                state.views.borrow_mut().push(view);
            }
        });
        let weak = Rc::downgrade(&state);
        session.signal("locked", move || {
            if let Some(state) = weak.upgrade() {
                state.secure.set(true);
                state.fingerprint();
            }
        });
        let app_copy = app.clone();
        let weak = Rc::downgrade(&state);
        session.signal("unlocked", move || {
            if let Some(state) = weak.upgrade() {
                state.secure.set(false);
            }
            app_copy.quit();
        });
        let app_copy = app.clone();
        let failure = failure.clone();
        session.signal("failed", move || {
            failure.set(true);
            app_copy.quit();
        });
        *active.borrow_mut() = Some((state, app.hold()));
        if !session.lock() {
            app.quit();
        }
    });
    let code = app.run_with_args(&[] as &[&str]);
    drop(hold);
    if failed.get() || code != glib::ExitCode::SUCCESS {
        return fail("Native session lock could not be acquired");
    }
    Ok(())
}
pub fn main(args: &[String]) -> Result<()> {
    if let [action] = args
        && matches!(action.as_str(), "poweroff" | "reboot" | "suspend")
    {
        return crate::workflows::runtime::run("systemctl", &[action]);
    }
    if !args.is_empty() {
        return fail("Usage: arch __session-lock");
    }
    if let Err(error) = run() {
        eprintln!("arch: {error}; using Hyprlock");
        return Err(Command::new("hyprlock").arg("-q").exec().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn until(condition: impl Fn() -> bool) {
        let start = Instant::now();
        let context = glib::MainContext::default();
        while !condition() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "native lock test timed out"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    #[ignore = "requires ARCH_LOCK_TEST_DISPLAY pointing to a disposable nested compositor"]
    fn native_input_and_pam_keep_session_locked_until_success() {
        let name = env::var("ARCH_LOCK_TEST_DISPLAY").expect("Set a disposable nested display");
        assert_ne!(
            env::var("WAYLAND_DISPLAY").ok().as_deref(),
            Some(name.as_str()),
            "Never test on the active display"
        );
        gtk4::init().unwrap();
        let display = gtk4::gdk::Display::open(Some(&name)).unwrap();
        gtk4::gdk::DisplayManager::get().set_default_display(&display);
        ui::style(&display);
        let app = gtk4::Application::builder()
            .application_id("org.arch.NativeLockTest")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let directory = CString::new(temp.path().as_os_str().as_encoded_bytes()).unwrap();
        fs::write(
            temp.path().join("password"),
            "auth required pam_deny.so\naccount required pam_permit.so\n",
        )
        .unwrap();
        let session = wayland::Session::new().unwrap();
        let state = Rc::new(State {
            app,
            session: session.clone(),
            user: "test-user".into(),
            assets: repo().join("assets/hyprlock"),
            fingerprint: temp.path().join("disabled"),
            secure: Cell::new(false),
            busy: Cell::new(false),
            password_service: c"password".into(),
            password_directory: Some(directory),
            views: RefCell::new(Vec::new()),
        });
        let weak = Rc::downgrade(&state);
        session.monitor(move |monitor| {
            let state = weak.upgrade().unwrap();
            let weak = Rc::downgrade(&state);
            let view = ui::View::new(
                &state.app,
                &state.assets,
                &state.user,
                Rc::new(move |password| {
                    if let Some(state) = weak.upgrade() {
                        state.submit(password);
                    }
                }),
            );
            state.session.assign(&view.window, &monitor);
            state.views.borrow_mut().push(view);
        });
        let weak = Rc::downgrade(&state);
        session.signal("locked", move || weak.upgrade().unwrap().secure.set(true));
        let unlocked = Rc::new(Cell::new(false));
        let done = unlocked.clone();
        session.signal("unlocked", move || done.set(true));
        assert!(session.lock());
        until(|| state.secure.get() && !state.views.borrow().is_empty());
        let view = {
            let views = state.views.borrow();
            (
                views[0].entry.clone(),
                views[0].reveal.clone(),
                views[0].submit.clone(),
                views[0].window.clone(),
            )
        };
        until(|| view.3.is_mapped());
        if let Ok(path) = env::var("ARCH_LOCK_TEST_CAPTURE") {
            let frames = Rc::new(Cell::new(0));
            let counted = frames.clone();
            view.3.add_tick_callback(move |_, _| {
                counted.set(counted.get() + 1);
                if counted.get() >= 3 {
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
            until(|| frames.get() >= 3);
            let snapshot = gtk4::Snapshot::new();
            let paintable = gtk4::WidgetPaintable::new(Some(&view.3));
            paintable.snapshot(
                &snapshot,
                f64::from(view.3.width()),
                f64::from(view.3.height()),
            );
            let node = snapshot.to_node().expect("native lock frame");
            view.3
                .renderer()
                .unwrap()
                .render_texture(&node, None)
                .save_to_png(path)
                .unwrap();
        }
        view.0.set_text("test-only");
        view.1.emit_clicked();
        assert!(gtk4::prelude::EntryExt::is_visible(&view.0));
        view.1.emit_clicked();
        assert!(!gtk4::prelude::EntryExt::is_visible(&view.0));
        view.2.emit_clicked();
        assert!(view.0.text().is_empty());
        assert!(!view.1.is_active());
        assert!(!view.2.is_sensitive());
        until(|| !state.busy.get());
        assert!(!unlocked.get());
        assert!(state.secure.get());
        assert!(view.2.is_sensitive());
        fs::write(
            temp.path().join("password"),
            "auth required pam_permit.so\naccount required pam_permit.so\n",
        )
        .unwrap();
        view.0.set_text("test-only");
        view.0.emit_activate();
        until(|| unlocked.get());
        assert!(view.0.text().is_empty());
    }
}
