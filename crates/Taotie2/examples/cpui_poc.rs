//! CPUI migration PoC — pre-flight check for replacing egui.
//!
//! Run: `cargo run -p Taotie2 --example cpui_poc`
//!
//! Verifies the four load-bearing mechanisms a port would rely on:
//! 1. `Waker`: a background thread wakes the idle loop, mirroring `backend/bridge.rs`'s
//!    `egui::Context::request_repaint`. Evidence: `[ui]` lines on stdout with no input.
//! 2. CJK input methods + bundled CJK/mono fonts (`FontSpec::Bytes`), matching `ui/fonts.rs`.
//! 3. Multi-window: a named child window with `Options::parent` + `skip_taskbar`, whose last
//!    position is restored on reopen — the native replacement for `ui/window_chrome.rs`.
//! 4. Virtualized 100k-row list + a sortable table (audit/tasks page stand-ins).

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use cpui::{Align, App, FontSpec, Options, TableColumn, Ui, Window};

const CJK_FONT: &[u8] = include_bytes!("../../../assets/fonts/bundled/NotoSansSC-Regular.otf");
const MONO_FONT: &[u8] = include_bytes!("../../../assets/fonts/bundled/DejaVuSansMono.ttf");

const LIST_ROWS: usize = 100_000;
const TABLE_ROWS: usize = 300;

fn child() -> Window {
    Window::named("poc-child")
}

fn perf() -> Window {
    Window::named("poc-perf")
}

struct PoC {
    started: Instant,
    /// `ui` invocations; one frame may run it twice — diagnostic for the port.
    frames: u64,
    ticker: Option<Receiver<u64>>,
    ticks: u64,
    last_tick: Option<Instant>,
    /// CJK / IME input probe.
    cjk: String,
    /// Child-window position persistence probe.
    child_seen: bool,
    child_pos: Option<(f32, f32)>,
    table_selected: Option<usize>,
    list_selected: Option<usize>,
}

impl PoC {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            frames: 0,
            ticker: None,
            ticks: 0,
            last_tick: None,
            cjk: String::new(),
            child_seen: false,
            child_pos: None,
            table_selected: None,
            list_selected: None,
        }
    }

    /// Spawns a ticker thread on first frame and polls it on every frame.
    /// The `[wake]` lines are printed by the thread; the `[ui]` lines only appear
    /// if the `Waker` actually roused the event loop (no input in this PoC run).
    fn poll_ticker(&mut self, ui: &mut Ui<'_>) {
        if self.ticker.is_none() {
            let (tx, rx) = channel();
            let waker = ui.waker();
            let started = self.started;
            std::thread::spawn(move || {
                let mut n: u64 = 0;
                loop {
                    std::thread::sleep(Duration::from_millis(1000));
                    n += 1;
                    let _ = tx.send(n);
                    println!(
                        "[wake] tick #{n} at +{:.1}s (sent from thread)",
                        started.elapsed().as_secs_f32()
                    );
                    waker.wake();
                }
            });
            self.ticker = Some(rx);
            println!("[poc] ticker spawned; expect one [ui] line per second with no input");
        }
        if let Some(n) = self.ticker.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.ticks = n;
            self.last_tick = Some(Instant::now());
            println!(
                "[ui] consumed tick #{n} at +{:.1}s (loop was woken)",
                self.started.elapsed().as_secs_f32()
            );
        }
    }

    fn main_window(&mut self, ui: &mut Ui<'_>) {
        self.poll_ticker(ui);
        ui.scroll().fill().p(20).gap(12).children(|ui| {
            ui.title("CPUI PoC — 迁移前置验证");
            ui.text(format_args!(
                "运行 {:.0}s · ui 调用 {} 次（一帧可能调用两次，属正常）",
                self.started.elapsed().as_secs_f32(),
                self.frames
            ))
            .muted();

            ui.card().children(|ui| {
                ui.heading("1 · Waker 跨线程唤醒");
                ui.text("后台线程每秒 wake 一次；无人操作时下方数字持续刷新 = 唤醒生效")
                    .muted();
                match self.last_tick {
                    Some(t) => ui.text(format_args!(
                        "tick #{} · 距上次 {:.2}s",
                        self.ticks,
                        t.elapsed().as_secs_f32()
                    )),
                    None => ui.text("ticker 尚未收到消息"),
                }
                .mono();
            });

            ui.card().children(|ui| {
                ui.heading("2 · 中文输入（IME）与内置字体");
                ui.text_input(&mut self.cjk)
                    .placeholder("在此输入中文：验证 IME 组字、光标移动、选区");
                ui.text(format_args!(
                    "内容「{}」 · {} 个字符",
                    self.cjk,
                    self.cjk.chars().count()
                ))
                .mono();
            });

            ui.card().children(|ui| {
                ui.heading("3 · 子窗口：parent / skip_taskbar / 位置记忆");
                ui.row().gap(8).children(|ui| {
                    if ui.button("打开子窗口").primary().clicked() {
                        let mut options = Options::new("PoC 子窗口")
                            .size(380, 230)
                            .parent(Window::MAIN)
                            .skip_taskbar(true);
                        if let Some((x, y)) = self.child_pos {
                            options = options.position(x, y);
                        }
                        ui.open_window(child(), options);
                    }
                    if ui.button("打开 10 万行列表").outline().clicked() {
                        let options = Options::new("PoC 虚拟列表").size(680, 560);
                        ui.open_window(perf(), options);
                    }
                });
                match self.child_pos {
                    Some((x, y)) => ui
                        .text(format_args!(
                            "子窗口上次位置 ({x:.0}, {y:.0})：移动后关闭，再开应回到原位"
                        ))
                        .muted(),
                    None => ui.text("尚未打开过子窗口").muted(),
                };
            });

            ui.card().children(|ui| {
                ui.heading(format_args!("4 · 表格（{TABLE_ROWS} 行，对应审计/任务页）"));
                let columns = [
                    TableColumn::new("#"),
                    TableColumn::new("编号"),
                    TableColumn::new("备注"),
                ];
                let mut selected = self.table_selected;
                ui.table(&columns, TABLE_ROWS)
                    .selected(&mut selected)
                    .show(|row, i| {
                        row.text(format_args!("{}", i + 1));
                        row.text(format_args!("0x{i:06X}"));
                        row.text(format_args!("第 {} 条审计样本记录", i + 1));
                    });
                self.table_selected = selected;
            });
        });
    }

    fn child_window(&mut self, ui: &mut Ui<'_>) {
        ui.set_title("PoC 子窗口");
        if self.child_seen {
            if let Some((x, y)) = ui.window_position() {
                self.child_pos = Some((x, y));
            }
        } else {
            self.child_seen = true;
        }
        ui.column().fill().p(16).gap(10).children(|ui| {
            ui.heading("parent 子窗口");
            ui.text("验证: 不出现在任务栏/Alt+Tab · 悬浮于主窗上方 · 主窗最小化时跟随 · 关闭重开恢复位置")
                .muted();
            if let Some((x, y)) = self.child_pos {
                ui.text(format_args!("当前位置 ({x:.0}, {y:.0})")).mono();
            }
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("关闭").clicked() {
                    ui.close_window();
                }
            });
        });
    }

    fn perf_window(&mut self, ui: &mut Ui<'_>) {
        ui.set_title("PoC 虚拟列表");
        ui.row().w_fill().px(16).py(10).gap(12).children(|ui| {
            ui.heading(format_args!("{LIST_ROWS} 行"));
            match self.list_selected {
                Some(i) => ui.text(format_args!("已选中第 {} 行", i + 1)).muted(),
                None => ui.text("滚动应当流畅；点击「选中」").muted(),
            };
        });
        let mut clicked = None;
        ui.list(LIST_ROWS).row_height(26).fill().show(|ui, i| {
            ui.row().fill().px(16).gap(12).children(|ui| {
                ui.text(i + 1).muted().w(64).text_align(Align::End);
                if ui.button("选中").small().clicked() {
                    clicked = Some(i);
                }
                ui.text(format_args!("第 {} 行 · 0x{i:06X} · 饕餮审计样本", i + 1))
                    .mono();
            });
        });
        if clicked.is_some() {
            self.list_selected = clicked;
        }
    }
}

impl App for PoC {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.frames += 1;
        let window = ui.window();
        if window == child() {
            self.child_window(ui);
        } else if window == perf() {
            self.perf_window(ui);
        } else {
            self.main_window(ui);
        }
    }
}

fn main() -> Result<(), cpui::Error> {
    let options = Options::new("CPUI PoC — 饕餮迁移验证")
        .size(940, 760)
        .min_size(720, 520)
        // System UI font first, bundled Noto Sans SC covers CJK; mono stack leads with
        // DejaVu and falls back to Noto for CJK inside `mono()` text.
        .font(FontSpec::Bytes(CJK_FONT))
        .mono_font(FontSpec::Bytes(MONO_FONT))
        .mono_font(FontSpec::Bytes(CJK_FONT));
    cpui::run(options, PoC::new())
}
