//! ast-gui: eframe/egui 本地界面 + 进程入口（argv 分发，spec §1/§6）。
//! GUI 与内嵌 MCP HTTP 服务共享同一个 `PortManager` 实例。

// Release 构建为 GUI 程序：双击不弹控制台窗口。CLI 子命令经管道读写仍正常。
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use ast_core::{Parity, PortConfig, PortManager};
use ast_gui::ansi;
use eframe::egui;
use std::sync::Arc;
use std::time::Duration;

/// 内嵌 MCP HTTP 服务默认端口（spec §5）。
const DEFAULT_MCP_PORT: u16 = 9527;
/// 单个页签终端视图上限：2 MiB，超出从头部按字符边界裁剪。
const MAX_VIEW_BYTES: usize = 2 * 1024 * 1024;
/// 串口新数据轮询间隔（日志游标增量读），同时作为界面重绘节拍。
/// 100ms：低于此间隔时 GUI 对串口输入/输出的显示延迟明显。
const POLL_INTERVAL_MS: u64 = 100;

const USAGE: &str = "\
AI Serial Term - serial terminal with MCP access

Usage:
  ast                                  Launch the GUI (also serves MCP over HTTP on 127.0.0.1:9527)
  ast --headless [--port <p>] [--lan] [--token <t>]
                                       Run the MCP HTTP server without a GUI
  ast mcp-stdio [--host <h>] [--port <p>] [--token <t>]
                                       Bridge MCP over stdio to a running HTTP server
  ast --help                           Show this help
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => run_gui(),
        Some("--help") | Some("-h") => print!("{}", USAGE),
        Some("mcp-stdio") => run_stdio(&args[1..]),
        Some("--headless") => run_headless(&args[1..]),
        Some(other) => {
            eprintln!("unknown argument: {other}\n");
            eprint!("{}", USAGE);
            std::process::exit(2);
        }
    }
}

/// 默认模式：GUI + 可开关的 MCP HTTP 服务（同进程共享 PortManager）。
/// 服务默认只监听 127.0.0.1；勾选 LAN 后绑定 0.0.0.0 且强制令牌（fail closed）。
/// 本地 AI 与远程 AI 可同时连接；GUI 页签实时显示双方收发（同一日志流）。
fn run_gui() {
    let manager = Arc::new(PortManager::new());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([720.0, 420.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "AI Serial Term",
        options,
        Box::new(move |cc| {
            install_cjk_fonts(&cc.egui_ctx);
            Ok(Box::new(AstApp::new(Arc::clone(&manager))))
        }),
    );
    if let Err(e) = result {
        eprintln!("GUI failed: {e}");
        std::process::exit(1);
    }
}

/// `ast mcp-stdio --host <h> --port <p> --token <t>`：stdio ↔ HTTP 代理。
fn run_stdio(args: &[String]) {
    let mut host = "127.0.0.1".to_string();
    let mut port = DEFAULT_MCP_PORT;
    let mut token: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" => host = take_value(args, &mut i, "--host"),
            "--port" => port = take_port(args, &mut i, "--port"),
            "--token" => token = Some(take_value(args, &mut i, "--token")),
            other => unknown_option(other, "mcp-stdio"),
        }
        i += 1;
    }

    if let Err(e) = ast_mcp::stdio::run(&host, port, token) {
        eprintln!("mcp-stdio failed: {e}");
        std::process::exit(1);
    }
}

/// `ast --headless --port <p> --lan --token <t>`：无 GUI 的 MCP HTTP 服务。
fn run_headless(args: &[String]) {
    let mut cfg = ast_mcp::http::HttpConfig::default();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => cfg.port = take_port(args, &mut i, "--port"),
            "--lan" => cfg.bind_lan = true,
            "--token" => cfg.token = Some(take_value(args, &mut i, "--token")),
            other => unknown_option(other, "--headless"),
        }
        i += 1;
    }

    let manager = Arc::new(PortManager::new());
    if let Err(e) = ast_mcp::http::serve(manager, cfg) {
        eprintln!("MCP HTTP server failed: {e}");
        std::process::exit(1);
    }
}

/// 取 flag 后面的值；缺失则报用法并退出。
fn take_value(args: &[String], i: &mut usize, flag: &str) -> String {
    *i += 1;
    match args.get(*i) {
        Some(value) => value.clone(),
        None => {
            eprintln!("missing value for {flag}\n");
            eprint!("{}", USAGE);
            std::process::exit(2);
        }
    }
}

/// 取 flag 后面的端口值；解析失败则报用法并退出。
fn take_port(args: &[String], i: &mut usize, flag: &str) -> u16 {
    let value = take_value(args, i, flag);
    match value.parse::<u16>() {
        Ok(port) => port,
        Err(_) => {
            eprintln!("invalid value for {flag}: {value}\n");
            eprint!("{}", USAGE);
            std::process::exit(2);
        }
    }
}

fn unknown_option(arg: &str, command: &str) -> ! {
    eprintln!("unknown argument for {command}: {arg}\n");
    eprint!("{}", USAGE);
    std::process::exit(2)
}

/// 单个串口页签的界面状态。
struct TabState {
    port: String,
    /// 已读到的日志字节偏移（spec §3 游标）。
    cursor: u64,
    /// 已累积的带时间戳终端文本。
    view: String,
    input: String,
    hex_send: bool,
    append_crlf: bool,
    auto_scroll: bool,
}

impl TabState {
    fn new(port: String) -> Self {
        Self {
            port,
            cursor: 0,
            view: String::new(),
            input: String::new(),
            hex_send: false,
            append_crlf: true,
            auto_scroll: true,
        }
    }
}

struct AstApp {
    manager: Arc<PortManager>,
    tabs: Vec<TabState>,
    active_tab: usize,
    port_name: String,
    baud_text: String,
    data_bits: u8,
    parity: Parity,
    stop_bits: u8,
    available_ports: Vec<String>,
    last_error: Option<String>,
    /// MCP 服务状态（GUI 开关控制，见 update 里的期望状态同步）。
    mcp: McpState,
}

/// 内嵌 MCP 服务的期望状态与当前线程。
struct McpState {
    enabled: bool,
    lan: bool,
    port: u16,
    token: String,
    /// 当前服务句柄（有值 = 正在运行）。
    running: Option<ast_mcp::http::Server>,
    /// 已生效的配置（用于检测变更后重启）。
    applied: Option<ast_mcp::http::HttpConfig>,
    /// 服务最近一次失败原因（绑定失败等），显示在工具栏。
    server_error: Option<String>,
}

impl Default for McpState {
    fn default() -> Self {
        Self {
            // MCP 默认开启：只监听 127.0.0.1，本机 AI 可用；远程需勾选 LAN。
            enabled: true,
            lan: false,
            port: DEFAULT_MCP_PORT,
            token: String::new(),
            running: None,
            applied: None,
            server_error: None,
        }
    }
}

impl McpState {
    /// 按期望状态启停服务；配置变化则重启。
    fn sync(&mut self, manager: &Arc<PortManager>) {
        let running = self.running.is_some();
        if self.enabled != running {
            if self.enabled {
                self.start(manager);
            } else {
                self.stop();
            }
            return;
        }
        // 运行中改了端口/LAN/令牌：重启应用新配置。
        if running && self.applied.as_ref() != Some(&mcp_cfg(self)) {
            self.stop();
            self.start(manager);
        }
    }

    fn start(&mut self, manager: &Arc<PortManager>) {
        self.server_error = None;
        let cfg = mcp_cfg(self);
        match ast_mcp::http::Server::start(Arc::clone(manager), cfg.clone()) {
            Ok(server) => {
                self.running = Some(server);
                self.applied = Some(cfg);
            }
            Err(e) => {
                self.server_error = Some(format!("MCP 启动失败: {e}"));
                self.applied = None;
            }
        }
    }

    fn stop(&mut self) {
        if let Some(server) = self.running.take() {
            server.shutdown();
        }
        self.applied = None;
    }
}

/// 期望的 MCP 服务配置。
fn mcp_cfg(state: &McpState) -> ast_mcp::http::HttpConfig {
    ast_mcp::http::HttpConfig {
        port: state.port,
        bind_lan: state.lan,
        token: if state.token.trim().is_empty() {
            None
        } else {
            Some(state.token.trim().to_string())
        },
    }
}

impl AstApp {
    fn new(manager: Arc<PortManager>) -> Self {
        let mut app = Self {
            manager,
            tabs: Vec::new(),
            active_tab: 0,
            port_name: String::new(),
            baud_text: "115200".to_string(),
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            available_ports: Vec::new(),
            last_error: None,
            mcp: McpState::default(),
        };
        app.refresh_ports();
        app
    }

    /// 拉取每个打开页签的新日志行，追加到终端视图。
    fn poll_tabs(&mut self) {
        for tab in self.tabs.iter_mut() {
            // 端口已被关闭（例如被 MCP 端关闭）时忽略，页签保留旧内容。
            let Ok(diff) = self.manager.read_log_diff(&tab.port, tab.cursor) else {
                continue;
            };
            if diff.reset {
                // 日志被截断/轮转：从头重放，避免重复追加。
                tab.view.clear();
            }
            if !diff.content.is_empty() {
                tab.view.push_str(&diff.content);
                trim_view(&mut tab.view);
            }
            tab.cursor = diff.next_cursor;
        }
    }

    fn toolbar_ui(&mut self, ui: &mut egui::Ui) {
        let selected_port = if self.port_name.is_empty() {
            "select...".to_string()
        } else {
            self.port_name.clone()
        };
        let mut do_open = false;
        let mut do_refresh = false;

        // 工具栏控件较多，允许换行，避免窗口较窄时被裁掉。
        ui.horizontal_wrapped(|ui| {
            ui.label("Port:");
            ui.add(egui::TextEdit::singleline(&mut self.port_name).desired_width(110.0));

            egui::ComboBox::from_label("Available")
                .selected_text(selected_port)
                .show_ui(ui, |ui| {
                    let ports = self.available_ports.clone();
                    for port in ports {
                        if ui
                            .selectable_label(self.port_name == port, port.as_str())
                            .clicked()
                        {
                            self.port_name = port;
                        }
                    }
                });

            ui.separator();
            ui.label("Baud:");
            ui.add(egui::TextEdit::singleline(&mut self.baud_text).desired_width(64.0));

            egui::ComboBox::from_label("Data")
                .selected_text(self.data_bits.to_string())
                .show_ui(ui, |ui| {
                    for bits in [5u8, 6, 7, 8] {
                        ui.selectable_value(&mut self.data_bits, bits, bits.to_string());
                    }
                });

            egui::ComboBox::from_label("Parity")
                .selected_text(parity_label(&self.parity))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.parity, Parity::None, "None");
                    ui.selectable_value(&mut self.parity, Parity::Odd, "Odd");
                    ui.selectable_value(&mut self.parity, Parity::Even, "Even");
                });

            egui::ComboBox::from_label("Stop")
                .selected_text(self.stop_bits.to_string())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.stop_bits, 1u8, "1");
                    ui.selectable_value(&mut self.stop_bits, 2u8, "2");
                });

            ui.separator();
            if ui.button("Open").clicked() {
                do_open = true;
            }
            if ui.button("Refresh ports").clicked() {
                do_refresh = true;
            }
        });

        // MCP 服务控制行：本地 AI（127.0.0.1）与远程 AI（LAN+token）可同开。
        ui.horizontal_wrapped(|ui| {
            ui.label("MCP:");
            ui.checkbox(&mut self.mcp.enabled, "启用");
            ui.checkbox(&mut self.mcp.lan, "局域网");
            ui.add(egui::TextEdit::singleline(&mut self.mcp.token)
                .password(true)
                .desired_width(120.0)
                .hint_text("LAN 令牌"));
            ui.add(egui::DragValue::new(&mut self.mcp.port).range(1..=65535));
            if let Some(err) = &self.mcp.server_error {
                ui.colored_label(egui::Color32::from_rgb(255, 90, 90), err.clone());
            } else if self.mcp.enabled {
                let bind = if self.mcp.lan { "0.0.0.0" } else { "127.0.0.1" };
                ui.colored_label(
                    egui::Color32::from_rgb(90, 200, 90),
                    format!("运行中 {bind}:{}", self.mcp.port),
                );
            }
        });

        if do_open {
            self.open_active_port();
        }
        if do_refresh {
            self.refresh_ports();
        }
    }

    /// 每端口一个页签；点 "x" 关闭并移除页签。
    fn tabs_ui(&mut self, ui: &mut egui::Ui) {
        let mut close_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            if self.tabs.is_empty() {
                ui.label("No ports open.");
                return;
            }
            for i in 0..self.tabs.len() {
                let selected = i == self.active_tab;
                let name = self.tabs[i].port.clone();
                if ui.selectable_label(selected, name.as_str()).clicked() {
                    self.active_tab = i;
                }
                if ui.small_button("x").clicked() {
                    close_idx = Some(i);
                }
                ui.separator();
            }
        });
        if let Some(idx) = close_idx {
            self.close_tab(idx);
        }
    }

    /// 当前页签的终端视图；auto_scroll 为真时固定在底部。
    fn terminal_ui(&mut self, ui: &mut egui::Ui) {
        let idx = self.active_tab;
        if idx >= self.tabs.len() {
            ui.label("No port open. Type a port name above and click Open.");
            return;
        }
        let tab = &mut self.tabs[idx];
        let frame = egui::Frame::none()
            .fill(egui::Color32::from_rgb(18, 18, 22))
            .inner_margin(8.0);
        frame.show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .stick_to_bottom(tab.auto_scroll)
                .show(ui, |ui| {
                    // 按 ANSI SGR 着色渲染；日志里的转义形式 \x1b[...m 也能识别。
                    ui.add(egui::Label::new(ansi::render_to_layout_job(
                        &tab.view, 14.0,
                    )));
                });
        });
    }

    /// 当前页签的发送框：Enter 或 Send 按钮发送；Tab 透传给远端 shell 做补全。
    fn send_ui(&mut self, ui: &mut egui::Ui) {
        let idx = self.active_tab;
        if idx >= self.tabs.len() {
            return;
        }
        let tab = &mut self.tabs[idx];

        let mut do_send = false;
        let mut do_tab = false;
        // 固定 id：需要在添加 TextEdit 之前查询它是否已有焦点。
        let input_id = egui::Id::new("ast_send_input");
        let input_focused = ui.memory(|m| m.has_focus(input_id));
        ui.horizontal(|ui| {
            ui.label("Send:");
            let width = ui.available_width();
            if input_focused {
                // 在 TextEdit 处理事件前消费 Tab，避免被输入框吞掉或切换焦点。
                // `lock_focus(true)` 同时让 egui 的 Tab 焦点遍历绕开这个输入框。
                let tab_pressed = ui.input_mut(|i| {
                    // winit 一般不为 Tab 生成 Event::Text，仍防御性清理。
                    i.events
                        .retain(|e| !matches!(e, egui::Event::Text(t) if t.as_str() == "\t"));
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                });
                if tab_pressed {
                    do_tab = true;
                }
            }
            let response = ui.add(
                egui::TextEdit::singleline(&mut tab.input)
                    .id(input_id)
                    .hint_text("text or hex bytes")
                    .desired_width(width)
                    .lock_focus(true),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                do_send = true;
                // 发送后保持焦点，方便连续输入。
                response.request_focus();
            }
            if do_tab {
                // 兜底：即使本帧焦点遍历抢走了 Tab，也把焦点留在发送框。
                response.request_focus();
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut tab.hex_send, "HEX");
            ui.checkbox(&mut tab.append_crlf, "CR+LF");
            ui.checkbox(&mut tab.auto_scroll, "Auto-scroll");
            if ui.button("Send").clicked() {
                do_send = true;
            }
        });

        // `tab` 的借用在此结束（NLL），可以再次可变借用 self。
        if do_tab {
            self.send_tab();
        }
        if do_send {
            self.send_active();
        }
    }

    /// 状态栏：当前页签日志路径 + 最近一次错误。
    fn status_ui(&mut self, ui: &mut egui::Ui) {
        let active_port = self.tabs.get(self.active_tab).map(|tab| tab.port.clone());
        let log_path = active_port.and_then(|port| {
            self.manager
                .list_open()
                .into_iter()
                .find(|info| info.config.name == port)
                .map(|info| info.log_path.display().to_string())
        });
        let error = self.last_error.clone();

        ui.horizontal(|ui| {
            match log_path {
                Some(path) => ui.label(format!("Log: {path}")),
                None => ui.label("Log: -"),
            };
            if let Some(error) = error {
                ui.colored_label(egui::Color32::RED, format!("Error: {error}"));
            }
        });
    }

    fn open_active_port(&mut self) {
        let name = self.port_name.trim().to_string();
        if name.is_empty() {
            self.last_error = Some("port name is empty".to_string());
            return;
        }

        let is_open = self
            .manager
            .list_open()
            .iter()
            .any(|info| info.config.name == name);

        // 已有页签：端口仍在则直接切换，已被别处关闭则丢弃陈旧页签后重开。
        if let Some(idx) = self.tabs.iter().position(|tab| tab.port == name) {
            if is_open {
                self.active_tab = idx;
                return;
            }
            self.tabs.remove(idx);
            self.fix_active_after_remove(idx);
        }

        // 端口已由 MCP 侧打开：直接建页签观察同一会话，不重复 open。
        if is_open {
            self.last_error = None;
            self.tabs.push(TabState::new(name));
            self.active_tab = self.tabs.len() - 1;
            return;
        }

        let baud = match self.baud_text.trim().parse::<u32>() {
            Ok(baud) if baud > 0 => baud,
            _ => {
                self.last_error = Some(format!("invalid baud rate: {}", self.baud_text.trim()));
                return;
            }
        };

        let mut cfg = PortConfig::new(name.clone(), baud);
        cfg.data_bits = self.data_bits;
        cfg.parity = self.parity.clone();
        cfg.stop_bits = self.stop_bits;

        match self.manager.open_port(cfg, None) {
            Ok(_info) => {
                self.last_error = None;
                self.tabs.push(TabState::new(name));
                self.active_tab = self.tabs.len() - 1;
            }
            Err(e) => self.last_error = Some(e.to_string()),
        }
    }

    fn refresh_ports(&mut self) {
        match self.manager.list_ports() {
            Ok(ports) => {
                self.available_ports = ports;
                self.last_error = None;
            }
            Err(e) => self.last_error = Some(e.to_string()),
        }
    }

    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(idx);
        self.fix_active_after_remove(idx);
        if let Err(e) = self.manager.close_port(&tab.port) {
            self.last_error = Some(e.to_string());
        }
    }

    /// 移除 idx 后修正活动页签下标。
    fn fix_active_after_remove(&mut self, idx: usize) {
        if self.active_tab > idx {
            self.active_tab -= 1;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len().saturating_sub(1);
        }
    }

    /// 把发送框内容按 HEX/文本编码后写入串口；成功则清空输入。
    fn send_active(&mut self) {
        let idx = self.active_tab;
        if idx >= self.tabs.len() {
            self.last_error = Some("no active port".to_string());
            return;
        }
        let tab = &mut self.tabs[idx];

        let bytes = if tab.hex_send {
            match parse_hex(&tab.input) {
                Ok(bytes) => bytes,
                Err(e) => {
                    self.last_error = Some(e);
                    return;
                }
            }
        } else {
            tab.input.as_bytes().to_vec()
        };
        let mut data = bytes;
        if tab.append_crlf {
            data.extend_from_slice(b"\r\n");
        }
        // 仅当最终（含 CR+LF）无任何字节时报错，允许直接回车发送换行。
        if data.is_empty() {
            self.last_error = Some("nothing to send".to_string());
            return;
        }

        match self.manager.send(&tab.port, &data) {
            Ok(()) => {
                tab.input.clear();
                self.last_error = None;
            }
            Err(e) => self.last_error = Some(e.to_string()),
        }
    }

    /// Tab 补全：把单个 0x09 字节发给远端 shell，不写输入框、不追加 CRLF，
    /// 由串口另一侧的 shell 决定补全结果。
    fn send_tab(&mut self) {
        let idx = self.active_tab;
        if idx >= self.tabs.len() {
            return;
        }
        let port = self.tabs[idx].port.clone();
        if let Err(e) = self.manager.send(&port, b"\t") {
            self.last_error = Some(e.to_string());
        }
    }
}

impl eframe::App for AstApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_tabs();
        // 期望状态（开关/LAN/端口/令牌）变化时同步 MCP 服务。
        self.mcp.sync(&self.manager);
        // 定时重绘，让后台线程写入的新数据尽快显示。
        ctx.request_repaint_after(Duration::from_millis(POLL_INTERVAL_MS));

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            self.toolbar_ui(ui);
        });
        if let Some(error) = self.last_error.clone() {
            egui::TopBottomPanel::top("error").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 90, 90),
                        format!("Error: {error}"),
                    );
                    if ui.small_button("dismiss").clicked() {
                        self.last_error = None;
                    }
                });
            });
        }
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            self.tabs_ui(ui);
        });
        // 先加状态栏，使其固定在窗口最底部；发送框位于其上方。
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            self.status_ui(ui);
        });
        egui::TopBottomPanel::bottom("send").show(ctx, |ui| {
            self.send_ui(ui);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            self.terminal_ui(ui);
        });
    }
}

/// egui 默认字体不含中日韩字形；加载系统中文字体作为 Proportional/Monospace 回退，
/// 否则中文（含板端 log 里的中文）显示为方块。找不到任何候选字体时静默跳过。
fn install_cjk_fonts(ctx: &egui::Context) {
    const CANDIDATES: &[&str] = &[
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyh.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    for path in CANDIDATES {
        let Ok(data) = std::fs::read(path) else {
            continue;
        };
        let mut fonts = egui::FontDefinitions::default();
        fonts
            .font_data
            .insert("cjk".to_owned(), egui::FontData::from_owned(data));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("cjk".to_owned());
        }
        ctx.set_fonts(fonts);
        return;
    }
}

/// 视图超过上限时从头部按字符边界裁剪。
fn trim_view(view: &mut String) {
    if view.len() <= MAX_VIEW_BYTES {
        return;
    }
    let mut cut = view.len() - MAX_VIEW_BYTES;
    while cut < view.len() && !view.is_char_boundary(cut) {
        cut += 1;
    }
    view.drain(..cut);
}

fn parity_label(parity: &Parity) -> &'static str {
    match parity {
        Parity::None => "None",
        Parity::Odd => "Odd",
        Parity::Even => "Even",
    }
}

/// 解析十六进制字符串，忽略空白；非法字符/奇数位返回可读错误。
fn parse_hex(input: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if digits.len() % 2 != 0 {
        return Err(format!("hex input has odd number of digits: {}", digits.len()));
    }
    let mut out = Vec::with_capacity(digits.len() / 2);
    for pair in digits.chunks_exact(2) {
        let hi = hex_val(pair[0])
            .ok_or_else(|| format!("invalid hex digit: {}", pair[0] as char))?;
        let lo = hex_val(pair[1])
            .ok_or_else(|| format!("invalid hex digit: {}", pair[1] as char))?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
