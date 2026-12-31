mod app;
mod assets;
mod backend;
mod compositor;
mod config;
mod ipc;
mod model;
mod status;
mod system_font;
mod theme;
mod tray;
mod ui;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::{ArgAction, Parser};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui_kit::*;

use crate::app::NmApp;
use crate::backend::{Backend, SecretEvent};
use crate::config::{LayoutMode, Page, Store};
use crate::ipc::Command;

#[derive(Parser, Debug)]
#[command(name = "nmrs-gui", disable_version_flag = true)]
struct Args {
    #[arg(short = 'V', long = "version", action = ArgAction::SetTrue)]
    version: bool,
    #[arg(long, value_enum)]
    page: Option<Page>,
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long, value_enum)]
    layout: Option<LayoutMode>,
    #[arg(long, default_value = "nmrs")]
    app_id: String,
    #[arg(long)]
    demo: bool,
    #[arg(
        long,
        group = "command",
        help = "Show or hide the running window; with --page, switch to that page first"
    )]
    toggle: bool,
    #[arg(long, group = "command", help = "Show and raise the running window")]
    show: bool,
    #[arg(
        long,
        group = "command",
        help = "Hide the running window, keeping it ready"
    )]
    hide: bool,
    #[arg(long, group = "command", help = "Quit the running instance")]
    quit: bool,
    #[arg(
        long,
        conflicts_with_all = ["command", "status", "page"],
        help = "Run in the system tray, starting without a window"
    )]
    tray: bool,
    #[arg(long, help = "Print network state as JSON and exit")]
    status: bool,
    #[arg(
        long,
        requires = "status",
        help = "With --status, print a line on every change"
    )]
    watch: bool,
}

impl Args {
    fn command(&self) -> Option<Command> {
        if self.toggle {
            Some(Command::Toggle(self.page))
        } else if self.show {
            Some(Command::Show(self.page))
        } else if self.hide {
            Some(Command::Hide)
        } else if self.quit {
            Some(Command::Quit)
        } else {
            None
        }
    }
}

struct Launcher {
    backend: Backend,
    config_path: Option<PathBuf>,
    layout: Option<LayoutMode>,
    app_id: String,
    hiding: Cell<bool>,
    app: RefCell<Option<WeakEntity<NmApp>>>,
}

impl Launcher {
    fn window(&self, cx: &App) -> Option<AnyWindowHandle> {
        cx.windows().into_iter().next()
    }

    fn handle(self: &Rc<Self>, command: Command, cx: &mut App) -> Task<String> {
        match command {
            Command::Show(page) => match self.window(cx) {
                Some(handle) => Task::ready(self.raise(handle, page, cx)),
                None => self.open(page, cx),
            },
            Command::Hide => match self.window(cx) {
                Some(handle) => Task::ready(self.hide(handle, cx)),
                None => Task::ready("ok".into()),
            },
            Command::Toggle(page) => match self.window(cx) {
                Some(handle) if page.is_some_and(|p| self.page(cx) != Some(p)) => {
                    Task::ready(self.raise(handle, page, cx))
                }
                Some(handle) => Task::ready(self.hide(handle, cx)),
                None => self.open(page, cx),
            },
            Command::Quit => {
                cx.quit();
                Task::ready("ok".into())
            }
        }
    }

    fn app(&self) -> Option<Entity<NmApp>> {
        self.app.borrow().as_ref().and_then(|app| app.upgrade())
    }

    fn secret(self: &Rc<Self>, event: SecretEvent, cx: &mut App) -> Task<()> {
        let shown = match event {
            SecretEvent::Request(..) => self.handle(Command::Show(None), cx),
            SecretEvent::Cancelled { .. } => Task::ready("ok".into()),
        };
        let launcher = self.clone();
        cx.spawn(async move |cx| {
            let shown = shown.await;
            if shown != "ok" {
                log::warn!("cannot show secret prompt: {shown}");
                return;
            }
            cx.update(|cx| launcher.prompt(event, cx));
        })
    }

    fn prompt(&self, event: SecretEvent, cx: &mut App) {
        let (Some(app), Some(handle)) = (self.app(), self.window(cx)) else {
            return;
        };
        let _ = handle.update(cx, |_, window, cx| {
            app.update(cx, |app, cx| match event {
                SecretEvent::Request(prompt, reply) => {
                    ui::secrets::push(app, prompt, reply, window, cx)
                }
                SecretEvent::Cancelled { path, setting } => {
                    ui::secrets::cancelled(app, &path, &setting, window, cx)
                }
            })
        });
    }

    fn page(&self, cx: &App) -> Option<Page> {
        Some(self.app()?.read(cx).page)
    }

    fn raise(&self, handle: AnyWindowHandle, page: Option<Page>, cx: &mut App) -> String {
        let app = self.app();
        let result = handle.update(cx, |_, window, cx| {
            if let (Some(page), Some(app)) = (page, app) {
                app.update(cx, |app, cx| app.go(page, window, cx));
            }
            window.activate_window();
        });
        match result {
            Ok(()) => "ok".into(),
            Err(err) => format!("error: {err}"),
        }
    }

    fn hide(&self, handle: AnyWindowHandle, cx: &mut App) -> String {
        self.hiding.set(true);
        match handle.update(cx, |_, window, _| window.remove_window()) {
            Ok(()) => "ok".into(),
            Err(err) => {
                self.hiding.set(false);
                format!("error: {err}")
            }
        }
    }

    fn open(self: &Rc<Self>, page: Option<Page>, cx: &mut App) -> Task<String> {
        let mut store = Store::new(self.config_path.clone());
        let (mut config, config_error): (config::Config, _) = match store.load() {
            Ok(config) => (config, None),
            Err(err) => (Default::default(), Some(err)),
        };
        if let Some(layout) = self.layout {
            config.layout.mode = layout;
        }
        let backend = self.backend.clone();
        let app_id = self.app_id.clone();

        let size = size(px(config.layout.width), px(config.layout.height));
        let options = WindowOptions {
            app_id: Some(app_id.clone()),
            titlebar: Some(TitlebarOptions {
                title: Some("nmrs".into()),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::centered(None, size, cx)),
            window_min_size: Some(gpui_kit::size(px(360.), px(420.))),
            window_background: if config.appearance.opacity < 1.0 {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        };

        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            theme::apply(&config.appearance, Some(window), cx);
            cx.new(|cx| {
                let app = NmApp::new(backend, store, config, page, app_id, window, cx);
                if let Some(err) = config_error {
                    use gpui_kit::component::WindowExt;
                    window.push_notification(
                        gpui_kit::component::notification::Notification::error(err)
                            .title("Config failed to load"),
                        cx,
                    );
                }
                app
            })
        });
        let launcher = self.clone();
        cx.spawn(async move |_| match opened.await {
            Ok((_, app)) => {
                *launcher.app.borrow_mut() = Some(app.downgrade());
                "ok".into()
            }
            Err(err) => format!("error: failed to open window: {err}"),
        })
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.version {
        println!(
            "nmrs-gui {} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("GIT_HASH")
        );
        return Ok(());
    }

    if args.status {
        return status::run(args.demo, args.config, args.watch);
    }

    let command = args.command();
    if let Some(mut stream) = ipc::connect(&args.app_id) {
        if args.tray {
            eprintln!("nmrs-gui is already running");
            std::process::exit(1);
        }
        let command = command.unwrap_or(Command::Show(args.page));
        let reply = ipc::send(&mut stream, &command)?;
        if reply != "ok" {
            eprintln!("{reply}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if matches!(command, Some(Command::Hide | Command::Quit)) {
        eprintln!("nmrs-gui is not running");
        std::process::exit(1);
    }

    let socket = ipc::socket_path(&args.app_id);
    let requests = ipc::serve(ipc::bind(&args.app_id)?);
    let backend = Backend::start(args.demo)?;
    let behavior = Store::new(args.config.clone())
        .load()
        .map(|c| c.behavior)
        .unwrap_or_default();
    let secrets = behavior.secret_agent.then(|| backend.secrets());
    let (tray_tx, tray_rx) = mpsc::unbounded();
    let resident = Arc::new(AtomicBool::new(args.tray));
    if args.tray {
        tray::spawn(backend.clone(), tray_tx, &behavior, resident.clone())?;
    }
    let launcher = Rc::new(Launcher {
        backend,
        config_path: args.config,
        layout: args.layout,
        app_id: args.app_id,
        hiding: Cell::new(false),
        app: RefCell::new(None),
    });
    let page = args.page;

    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_quit_mode(QuitMode::Explicit);
            app::bind_keys(cx);
            for err in theme::load(cx) {
                log::warn!("{err}");
            }

            if !resident.load(Ordering::Relaxed) {
                let opened = launcher.open(page, cx);
                cx.spawn(async move |cx| {
                    let reply = opened.await;
                    if reply != "ok" {
                        eprintln!("{reply}");
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
            }

            let closed = launcher.clone();
            cx.on_window_closed(move |cx, _| {
                if !closed.hiding.replace(false) && !resident.load(Ordering::Relaxed) {
                    cx.quit();
                }
            })
            .detach();

            if let Some(mut secrets) = secrets {
                let prompter = launcher.clone();
                cx.spawn(async move |cx| {
                    while let Some(event) = secrets.next().await {
                        cx.update(|cx| prompter.secret(event, cx)).await;
                    }
                })
                .detach();
            }

            let served = launcher.clone();
            cx.spawn(async move |cx| {
                let mut requests = futures::stream::select(requests, tray_rx);
                while let Some((command, reply)) = requests.next().await {
                    let result = cx.update(|cx| served.handle(command, cx)).await;
                    let _ = reply.send(result);
                }
            })
            .detach();
        });
    std::fs::remove_file(socket).ok();
    Ok(())
}
