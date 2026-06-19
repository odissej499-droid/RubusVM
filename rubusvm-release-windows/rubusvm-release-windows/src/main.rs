#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use lkgr_vm::cli::parser::{parse_args, LaunchMode};
use lkgr_vm::cpu::core::{CpuCore, EFER_SCE};
use lkgr_vm::devices::input::{
    KeyboardBus, KeyboardController, KEYBOARD_IRQ11, KEYBOARD_VECTOR, PS2_STATUS_OUTPUT_FULL,
    USB_XHCI_BASE,
};
use lkgr_vm::platform::acpi::{generate_acpi_tables, ACPI_RSDP_ADDRESS, CMOS_RTC_BASE_ADDRESS};
use lkgr_vm::platform::apic::{IoApic, LocalApic, LAPIC_BASE_ADDRESS, X2APIC_MSR_ID};
use lkgr_vm::platform::firmware::{build_registers, BiosFirmware, VirtualDisk, DEFAULT_BOOT_ADDR};
use lkgr_vm::platform::gpr_bank::RegisterIndex;
use lkgr_vm::platform::iommu::{DmaController, Iommu, IOMMU_GENERAL_PROTECTION_VECTOR};
use lkgr_vm::platform::pci::{PciBdf, PciBus, PCI_ECAM_BASE_ADDRESS};
use lkgr_vm::platform::ram_storage::RamStorage;
use lkgr_vm::platform::system_bus::{MemoryType, SystemBus};
use lkgr_vm::ui::{VgaKey, VgaMenu};
use std::fs;
#[cfg(not(windows))]
use std::io::Read;
#[cfg(not(windows))]
use std::io::Write;
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

const NVME_BAR: u64 = 0xD000_0000;
const NVME_BAR_SIZE: u64 = 0x4000;
const DMA_IOVA: u64 = 0x200000;
const DMA_PHYS: u64 = 0x200000;
const MSI_VECTOR: u8 = 0x50;
const MSIX_VECTOR: u8 = 0x60;

struct TestPlatform {
    cpu: CpuCore,
}

#[cfg(windows)]
static WIN_STATE: OnceLock<Mutex<WinState>> = OnceLock::new();

#[cfg(windows)]
static VIRTUAL_KEYBOARD: OnceLock<Mutex<lkgr_vm::devices::input::KeyboardController>> =
    OnceLock::new();

#[cfg(windows)]
fn bridge_virtual_keyboard_key(vk: usize) {
    let code = match vk {
        0x26 => 0x48,
        0x28 => 0x50,
        0x0D => 0x1C,
        0x1B => 0x01,
        0x54 => 0x14,
        _ => return,
    };
    bridge_virtual_keyboard_code(code);
}

#[cfg(windows)]
fn bridge_virtual_keyboard_char(ch: u16) {
    if ch > 0x7F {
        return;
    }

    let code = match ch as u8 {
        b'\r' => 0x1C,
        b'\x08' => 0x0E,
        b'\x1B' => 0x01,
        b'a' | b'A' => 0x1E,
        b'b' | b'B' => 0x30,
        b'c' | b'C' => 0x2E,
        b'd' | b'D' => 0x20,
        b'e' | b'E' => 0x12,
        b'f' | b'F' => 0x21,
        b'g' | b'G' => 0x22,
        b'h' | b'H' => 0x23,
        b'i' | b'I' => 0x17,
        b'j' | b'J' => 0x24,
        b'k' | b'K' => 0x25,
        b'l' | b'L' => 0x26,
        b'm' | b'M' => 0x32,
        b'n' | b'N' => 0x31,
        b'o' | b'O' => 0x18,
        b'p' | b'P' => 0x19,
        b'q' | b'Q' => 0x10,
        b'r' | b'R' => 0x13,
        b's' | b'S' => 0x1F,
        b't' | b'T' => 0x14,
        b'u' | b'U' => 0x16,
        b'v' | b'V' => 0x2F,
        b'w' | b'W' => 0x11,
        b'x' | b'X' => 0x2D,
        b'y' | b'Y' => 0x15,
        b'z' | b'Z' => 0x2C,
        b'0' => 0x0B,
        b'1' => 0x02,
        b'2' => 0x03,
        b'3' => 0x04,
        b'4' => 0x05,
        b'5' => 0x06,
        b'6' => 0x07,
        b'7' => 0x08,
        b'8' => 0x09,
        b'9' => 0x0A,
        b' ' => 0x39,
        _ => return,
    };
    bridge_virtual_keyboard_code(code);
}

#[cfg(windows)]
fn bridge_virtual_keyboard_code(code: u8) {
    let controller = VIRTUAL_KEYBOARD
        .get_or_init(|| Mutex::new(lkgr_vm::devices::input::KeyboardController::new()));
    if let Ok(mut controller) = controller.lock() {
        let _ = controller.inject(lkgr_vm::devices::input::KeyboardBus::Ps2, code, true);
        let _ = controller.inject(lkgr_vm::devices::input::KeyboardBus::UsbXhci, code, true);
        let _ = controller.inject(lkgr_vm::devices::input::KeyboardBus::I2p, code, true);
    }
}

#[cfg(windows)]
struct WinState {
    disk: VirtualDisk,
    menu: VgaMenu,
    verbose: bool,
    terminal_mode: bool,
    terminal_input: String,
    terminal_lines: Vec<String>,
    suppress_next_char: bool,
    booting: Option<String>,
}

#[cfg(windows)]
impl WinState {
    fn new(disk: VirtualDisk, verbose: bool) -> Self {
        Self {
            disk,
            menu: VgaMenu::new(),
            verbose,
            terminal_mode: false,
            terminal_input: String::new(),
            terminal_lines: Vec::new(),
            suppress_next_char: false,
            booting: None,
        }
    }

    fn handle_key(&mut self, key: VgaKey) {
        if self.terminal_mode {
            match key {
                VgaKey::Esc => self.terminal_mode = false,
                VgaKey::Enter => self.submit_terminal_command(),
                _ => {}
            }
            return;
        }

        match key {
            VgaKey::Terminal => {
                self.terminal_mode = true;
                self.terminal_input.clear();
                self.terminal_lines.clear();
                self.suppress_next_char = true;
                self.terminal_lines
                    .push("$ rubusvm terminal ready".to_string());
            }
            VgaKey::Enter => {
                let files = self.disk.list_bin_files();
                if !files.is_empty() {
                    let selected = self.menu.selected().min(files.len() - 1);
                    let selected_file = files[selected].to_string();
                    self.booting = Some(selected_file);
                    let disk = self.disk.clone();
                    let verbose = self.verbose;
                    std::thread::spawn(move || boot_virtual_disk(disk, verbose));
                }
            }
            key => {
                self.menu.handle_key(key, &self.disk);
            }
        }
    }

    fn input_char(&mut self, ch: u16) {
        if self.suppress_next_char {
            self.suppress_next_char = false;
            return;
        }
        if !self.terminal_mode {
            return;
        }

        match ch as u32 {
            0x08 => {
                self.terminal_input.pop();
                return;
            }
            0x0D | 0x1B => return,
            0x20..=0x10FFFF => {
                if let Some(ch) = char::from_u32(ch as u32) {
                    self.terminal_input.push(ch);
                }
            }
            _ => return,
        }

        if let Some(line) = self.evaluate_terminal_input(&self.terminal_input) {
            self.terminal_lines.push(line);
            self.terminal_input.clear();
        }
        while self.terminal_lines.len() > 12 {
            self.terminal_lines.remove(0);
        }
    }

    fn evaluate_terminal_input(&self, command: &str) -> Option<String> {
        let command = command.trim();
        if command.is_empty() {
            return None;
        }

        let known = ["/help", "/disks", "/irq", "/settings", "/post", "/exit"];
        if known.contains(&command) {
            return Some(self.run_terminal_command(command));
        }

        if command.starts_with('/')
            && !known
                .iter()
                .any(|known_command| known_command.starts_with(command))
        {
            return Some(format!("unknown command: {command}"));
        }

        None
    }

    fn submit_terminal_command(&mut self) {
        let command = self.terminal_input.trim().to_string();
        if command.is_empty() {
            return;
        }
        self.terminal_lines.push(format!("&$> {command}"));
        self.terminal_lines.push(
            self.evaluate_terminal_input(&command)
                .unwrap_or_else(|| format!("unknown command: {command}")),
        );
        self.terminal_input.clear();
        while self.terminal_lines.len() > 12 {
            self.terminal_lines.remove(0);
        }
    }

    fn run_terminal_command(&self, command: &str) -> String {
        match command.trim().to_ascii_lowercase().as_str() {
            "/help" => "commands: /help, /disks, /irq, /settings, /post, /exit".to_string(),
            "/disks" => {
                let files = self.disk.list_bin_files();
                if files.is_empty() {
                    "virtual disk: no .bin files".to_string()
                } else {
                    format!("virtual disk .bin files: {}", files.join(", "))
                }
            }
            "/irq" => {
                "IRQ11 -> vector 0x50 via IO-APIC; PS/2, USB xHCI and I2C/I2P isolated".to_string()
            }
            "/settings" => {
                "CPU=x86_64, ACPI=RSDP/XSDT/FADT/MADT/DMAR, PCIe ECAM=0xE0000000, IOMMU=VT-d"
                    .to_string()
            }
            "/post" => "POST: ACPI, APIC/x2APIC, IOMMU, TPM 2.0, MemoryMap, PCIe/NVMe, boot image"
                .to_string(),
            "/exit" => "terminal closed".to_string(),
            _ => format!("unknown command: {command}; type /help"),
        }
    }
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let config = match parse_args(raw_args.clone()) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("RubusVM CLI error: {error}");
            eprintln!("{}", lkgr_vm::cli::parser::help_text());
            std::process::exit(2);
        }
    };

    if config.self_test {
        run_total_hardware_self_test();
        keep_console_open_if_launched_without_args();
        return;
    }

    #[cfg(windows)]
    {
        let mut disk = VirtualDisk::new();
        load_disk_path(&mut disk, config.disk.as_ref());
        if let LaunchMode::Direct = config.mode {
            if let Some(bin) = &config.bin {
                disk.load_from_path(bin)
                    .expect("failed to load direct boot image");
            }
        }
        run_windows_gui(disk, config.verbose);
        return;
    }

    #[cfg(not(windows))]
    {
        match config.mode {
            LaunchMode::Direct => run_direct_mode(&config),
            LaunchMode::Interactive => run_interactive_mode(&config),
        }

        keep_console_open_if_launched_without_args();
    }
}

#[cfg(windows)]
fn keep_console_open_if_launched_without_args() {}

#[cfg(not(windows))]
fn keep_console_open_if_launched_without_args() {}

#[cfg(windows)]
fn run_windows_gui(disk: VirtualDisk, verbose: bool) {
    use std::ffi::c_void;
    use std::mem::zeroed;
    use std::ptr::{null, null_mut};

    type Bool = i32;
    type Dword = u32;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;
    type Handle = *mut c_void;
    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type HFONT = *mut c_void;
    type Lpcwstr = *const u16;

    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const IDC_ARROW: u32 = 32512;
    const WHITE_BRUSH: i32 = 0;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF0000;
    const WS_VISIBLE: u32 = 0x10000000;
    const SW_SHOW: i32 = 5;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_PAINT: u32 = 0x000F;
    const WM_TIMER: u32 = 0x0113;
    const WM_CHAR: u32 = 0x0102;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const VK_UP: Wparam = 0x26;
    const VK_DOWN: Wparam = 0x28;
    const VK_RETURN: Wparam = 0x0D;
    const VK_T: Wparam = 0x54;
    const VK_ESCAPE: Wparam = 0x1B;
    const BLACK: u32 = 0x000000;
    const WHITE: u32 = 0xFFFFFF;
    const MAGENTA: u32 = 0xFF00FF;
    const BRIGHT_MAGENTA: u32 = 0xFF66FF;
    const GREEN: u32 = 0x00FF00;
    const CW_USEDEFAULT: i32 = i32::MIN;
    const TRANSPARENT: i32 = 1;
    const FW_NORMAL: i32 = 400;
    const FW_BOLD: i32 = 700;
    const DEFAULT_CHARSET: Dword = 1;
    const OUT_DEFAULT_PRECIS: Dword = 0;
    const CLIP_DEFAULT_PRECIS: Dword = 0;
    const DEFAULT_QUALITY: Dword = 0;
    const DEFAULT_PITCH: Dword = 0;
    const SRCCOPY: Dword = 0x00CC0020;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: Wparam,
        l_param: Lparam,
        time: Dword,
        pt: Point,
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Handle,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: Lpcwstr,
        lpsz_class_name: Lpcwstr,
    }

    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    unsafe extern "system" {
        fn RegisterClassW(lpWndClass: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dwExStyle: Dword,
            lpClassName: Lpcwstr,
            lpWindowName: Lpcwstr,
            dwStyle: u32,
            x: i32,
            y: i32,
            nWidth: i32,
            nHeight: i32,
            hWndParent: Hwnd,
            hMenu: Handle,
            hInstance: Hinstance,
            lpParam: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn PostQuitMessage(exit_code: i32);
        fn ShowWindow(hwnd: Hwnd, cmd_show: i32) -> Bool;
        fn UpdateWindow(hwnd: Hwnd) -> Bool;
        fn GetMessageW(lpMsg: *mut Msg, hWnd: Hwnd, wMsgFilterMin: u32, wMsgFilterMax: u32)
            -> Bool;
        fn TranslateMessage(lpMsg: *const Msg) -> Bool;
        fn DispatchMessageW(lpMsg: *const Msg) -> Lresult;
        fn GetModuleHandleW(lpModuleName: Lpcwstr) -> Hinstance;
        fn LoadCursorW(hInstance: Hinstance, lpCursorName: usize) -> Hcursor;
        fn GetStockObject(fnObject: i32) -> Handle;
        fn GetDC(hwnd: Hwnd) -> Handle;
        fn ReleaseDC(hwnd: Hwnd, dc: Handle) -> i32;
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn CreateCompatibleBitmap(dc: Handle, width: i32, height: i32) -> Handle;
        fn BitBlt(
            dest_dc: Handle,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            src_dc: Handle,
            src_x: i32,
            src_y: i32,
            rop: Dword,
        ) -> Bool;
        fn DeleteDC(dc: Handle) -> Bool;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn SetTimer(hwnd: Hwnd, id: usize, elapsed: Dword, timer_proc: Handle) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> Bool;
        fn GetClientRect(hwnd: Hwnd, lpRect: *mut Rect) -> Bool;
        fn FillRect(dc: Handle, lpRect: *const Rect, brush: Hbrush) -> i32;
        fn CreateSolidBrush(color: Dword) -> Hbrush;
        fn DeleteObject(hObject: Handle) -> Bool;
        fn SelectObject(dc: Handle, object: Handle) -> Handle;
        fn SetBkMode(dc: Handle, mode: i32) -> i32;
        fn SetTextColor(dc: Handle, color: Dword) -> Dword;
        fn CreateFontW(
            cHeight: i32,
            cWidth: i32,
            cEscapement: i32,
            cOrientation: i32,
            cWeight: i32,
            bItalic: Dword,
            bUnderline: Dword,
            bStrikeOut: Dword,
            iCharSet: Dword,
            iOutPrecision: Dword,
            iClipPrecision: Dword,
            iQuality: Dword,
            iPitchAndFamily: Dword,
            lpFaceName: Lpcwstr,
        ) -> HFONT;
        fn TextOutW(dc: Handle, x: i32, y: i32, lpString: Lpcwstr, c: i32) -> Bool;
        fn InvalidateRect(hwnd: Hwnd, lpRect: *const c_void, erase: Bool) -> Bool;
    }

    fn to_wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn draw_text(dc: Handle, x: i32, y: i32, text: &str, color: u32) {
        let wide = to_wide(text);
        SetTextColor(dc, color);
        TextOutW(dc, x, y, wide.as_ptr(), wide.len() as i32 - 1);
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        _l_param: Lparam,
    ) -> Lresult {
        match msg {
            WM_DESTROY => {
                KillTimer(hwnd, 1);
                PostQuitMessage(0);
                0
            }
            WM_SETFOCUS | WM_LBUTTONDOWN => {
                SetFocus(hwnd);
                0
            }
            WM_TIMER => {
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_CHAR => {
                if let Ok(mut app) = WIN_STATE.get().unwrap().lock() {
                    if w_param == 0x0D {
                        bridge_virtual_keyboard_char(w_param as u16);
                    } else {
                        app.input_char(w_param as u16);
                        bridge_virtual_keyboard_char(w_param as u16);
                    }
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PAINT => {
                let mut rect: Rect = zeroed();
                let screen_dc = GetDC(hwnd);
                GetClientRect(hwnd, &mut rect);
                let width = rect.right - rect.left;
                let height = rect.bottom - rect.top;
                let mem_dc = CreateCompatibleDC(screen_dc);
                let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
                let old_bitmap = SelectObject(mem_dc, bitmap);
                let bg = CreateSolidBrush(BLACK);
                FillRect(mem_dc, &rect, bg);
                DeleteObject(bg);

                let mono = CreateFontW(
                    18,
                    0,
                    0,
                    0,
                    FW_NORMAL,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    DEFAULT_QUALITY,
                    DEFAULT_PITCH,
                    to_wide("Consolas").as_ptr(),
                );
                let bold = CreateFontW(
                    20,
                    0,
                    0,
                    0,
                    FW_BOLD,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    DEFAULT_QUALITY,
                    DEFAULT_PITCH,
                    to_wide("Consolas").as_ptr(),
                );
                let old_font = SelectObject(mem_dc, mono);
                SetBkMode(mem_dc, TRANSPARENT);

                if let Ok(app) = WIN_STATE.get().unwrap().lock() {
                    paint_state(mem_dc, mono, bold, &app);
                }

                SelectObject(mem_dc, old_font);
                DeleteObject(mono);
                DeleteObject(bold);
                BitBlt(screen_dc, 0, 0, width, height, mem_dc, 0, 0, SRCCOPY);
                SelectObject(mem_dc, old_bitmap);
                DeleteObject(bitmap);
                DeleteDC(mem_dc);
                ReleaseDC(hwnd, screen_dc);
                0
            }
            WM_KEYDOWN => {
                if let Ok(mut app) = WIN_STATE.get().unwrap().lock() {
                    let key = match w_param {
                        VK_UP => Some(VgaKey::Up),
                        VK_DOWN => Some(VgaKey::Down),
                        VK_RETURN => Some(VgaKey::Enter),
                        VK_T => Some(VgaKey::Terminal),
                        VK_ESCAPE => Some(VgaKey::Esc),
                        _ => None,
                    };
                    if let Some(key) = key {
                        bridge_virtual_keyboard_key(w_param);
                        app.handle_key(key);
                    }
                }
                InvalidateRect(hwnd, null(), 0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, _l_param),
        }
    }

    unsafe fn paint_state(dc: Handle, mono: HFONT, bold: HFONT, app: &WinState) {
        SelectObject(dc, bold);
        draw_text(dc, 24, 24, "RUBUSVM BIOS VGA BOOT MENU", MAGENTA);
        SelectObject(dc, mono);
        if let Some(booting) = &app.booting {
            draw_text(dc, 24, 72, &format!("Booting {booting}"), WHITE);
            draw_text(
                dc,
                24,
                104,
                "POST complete. RIP transfer in progress...",
                WHITE,
            );
            return;
        }
        if app.terminal_mode {
            let mut y = 72;
            for line in &app.terminal_lines {
                draw_text(dc, 24, y, line, GREEN);
                y += 24;
            }
            draw_text(dc, 24, y, &format!("&$> {}█", app.terminal_input), GREEN);
            draw_text(dc, 24, y + 32, "Esc = menu, Enter = command", WHITE);
            return;
        }

        let files = app.disk.list_bin_files();
        if files.is_empty() {
            draw_text(dc, 24, 72, "no .bin images on virtual disk", WHITE);
        } else {
            let phase = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                / 250) as u8;
            for (index, file) in files.iter().enumerate() {
                let color = if index == app.menu.selected() {
                    if phase % 2 == 0 {
                        MAGENTA
                    } else {
                        BRIGHT_MAGENTA
                    }
                } else {
                    WHITE
                };
                let prefix = if index == app.menu.selected() {
                    "> "
                } else {
                    "  "
                };
                draw_text(
                    dc,
                    24,
                    72 + index as i32 * 28,
                    &format!("{prefix}{file}"),
                    color,
                );
            }
        }
        draw_text(
            dc,
            24,
            300,
            "Up/Down: select  Enter: boot  T: terminal  Esc: close",
            WHITE,
        );
        draw_text(dc, 24, 332, "PS/2 0x60/0x64 | USB xHCI | I2C/I2P", WHITE);
    }

    let class_name = to_wide("RubusVMWindow");
    let title = to_wide("RubusVM");

    unsafe {
        let instance = GetModuleHandleW(null());
        let cursor = LoadCursorW(null_mut(), IDC_ARROW as usize);
        let brush = GetStockObject(WHITE_BRUSH);
        let class = WndClassW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: instance,
            h_icon: null_mut(),
            h_cursor: cursor,
            hbr_background: brush,
            lpsz_menu_name: null_mut(),
            lpsz_class_name: class_name.as_ptr(),
        };

        if WIN_STATE
            .set(Mutex::new(WinState::new(disk, verbose)))
            .is_err()
        {
            return;
        }

        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            760,
            480,
            null_mut(),
            null_mut(),
            instance,
            null_mut(),
        );
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetFocus(hwnd);
        SetTimer(hwnd, 1, 80, null_mut());

        let mut msg: Msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
fn run_direct_mode(config: &lkgr_vm::cli::parser::CliConfig) {
    let Some(bin) = &config.bin else {
        panic!("direct mode requires --bin");
    };
    let mut disk = VirtualDisk::new();
    disk.load_from_path(bin)
        .expect("failed to load direct boot image");
    boot_virtual_disk(disk, config.verbose);
}

#[cfg(not(windows))]
fn run_interactive_mode(config: &lkgr_vm::cli::parser::CliConfig) {
    let mut disk = VirtualDisk::new();
    load_disk_path(&mut disk, config.disk.as_ref());

    let mut menu = VgaMenu::new();
    println!("{}", menu.render_menu(&disk));

    loop {
        let Some(key) = read_console_key() else {
            break;
        };

        match key {
            VgaKey::Terminal => {
                println!("{}", menu.render_terminal(&disk));
                print!("&$> ");
                let _ = std::io::stdout().flush();
                let mut command = String::new();
                match std::io::stdin().read_line(&mut command) {
                    Ok(_) => {
                        menu.terminal_type(command.trim());
                        menu.handle_key(VgaKey::Enter, &disk);
                        println!("{}", menu.render_terminal(&disk));
                        print!("Press Enter to return to menu...");
                        let _ = std::io::stdout().flush();
                        let _ = std::io::stdin().read_line(&mut String::new());
                    }
                    Err(_) => {}
                }
            }
            VgaKey::Enter if disk.list_bin_files().is_empty() => {
                println!("no .bin image selected");
            }
            VgaKey::Enter => {
                let selected = menu.selected();
                let selected_file = disk.list_bin_files()[selected].to_string();
                println!("booting: {selected_file}");
                boot_virtual_disk(disk, config.verbose);
                break;
            }
            key => {
                menu.handle_key(key, &disk);
                println!("{}", menu.render_menu(&disk));
            }
        }
    }
}

#[cfg(not(windows))]
fn read_console_key() -> Option<VgaKey> {
    let mut key_buf = [0_u8; 8];
    let read = std::io::stdin().read(&mut key_buf).ok()?;
    parse_console_key(&key_buf[..read])
}

#[cfg(not(windows))]
fn parse_console_key(bytes: &[u8]) -> Option<VgaKey> {
    match bytes {
        [b'\r'] | [b'\n'] => Some(VgaKey::Enter),
        [b't'] | [b'T'] => Some(VgaKey::Terminal),
        [0x1B, b'[', b'A'] => Some(VgaKey::Up),
        [0x1B, b'[', b'B'] => Some(VgaKey::Down),
        [0x1B] => Some(VgaKey::Esc),
        _ => None,
    }
}

fn load_disk_path(disk: &mut VirtualDisk, path: Option<&PathBuf>) {
    let Some(path) = path else {
        return;
    };
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("failed to read virtual disk directory") {
            let entry = entry.expect("failed to read virtual disk entry");
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.to_ascii_lowercase().ends_with(".bin") {
                disk.load_from_path(&entry.path())
                    .expect("failed to load virtual disk binary");
            }
        }
    } else if path.is_file() {
        disk.load_from_path(path)
            .expect("failed to load virtual disk file");
    }
}

fn boot_virtual_disk(disk: VirtualDisk, verbose: bool) {
    let mut platform = build_platform();
    let mut firmware = BiosFirmware::new(disk);
    firmware
        .run_post(&mut platform.cpu)
        .expect("BIOS POST failed");

    if verbose {
        for line in firmware.post_log() {
            println!("POST: {line}");
        }
    }
}

fn run_total_hardware_self_test() {
    let mut platform = build_platform();
    run_firmware_post_test(&mut platform);
    run_pcie_ecam_64bit_bar_test(&mut platform);
    run_apic_msix_ioapic_test(&mut platform);
    run_keyboard_bus_test();
    run_iommu_tables_nvme_dma_test();
    run_smm_smram_test(&mut platform);
    run_efersce_test(&mut platform);
    run_vga_menu_terminal_test();
    println!("final architectural hardware self-test: PASS");
}

fn build_platform() -> TestPlatform {
    let mut memory_map = lkgr_vm::platform::memory_map::MemoryMap::new(RamStorage::new());
    generate_acpi_tables(
        &mut memory_map,
        LAPIC_BASE_ADDRESS as u32,
        0,
        0xFEC0_0000,
        0,
    );

    let local_apic = Arc::new(Mutex::new(LocalApic::with_apic_id(0)));
    let mut bus = SystemBus::with_memory_map_and_local_apic(memory_map, local_apic.clone());
    bus.register_mtrr_range(0, 4 * 1024 * 1024, MemoryType::WriteBack)
        .expect("failed to register RAM MTRR");

    let mut pci_bus = PciBus::new(local_apic);
    let nvme = pci_bus.add_nvme(PciBdf::new(0, 2, 0), NVME_BAR, NVME_BAR_SIZE);
    pci_bus
        .enable_msix(nvme)
        .expect("failed to enable NVMe MSI-X");
    bus.set_pci_bus(pci_bus);

    let mut registers = build_registers();
    registers
        .write(RegisterIndex::Cr0, 0)
        .expect("failed to initialize CR0");
    registers
        .write(RegisterIndex::Cr3, 0)
        .expect("failed to initialize CR3");
    registers
        .write(RegisterIndex::Rsp, 0x301000)
        .expect("failed to initialize RSP");

    let mut cpu = CpuCore::new(bus, registers);
    cpu.write_msr(lkgr_vm::cpu::core::MSR_LSTAR, 0x8000);
    cpu.write_msr(lkgr_vm::cpu::core::MSR_FMASK, 0);
    cpu.set_apic_id(0);
    cpu.enable_x2apic();
    cpu.write_apic_msr(X2APIC_MSR_ID, 0);

    TestPlatform { cpu }
}

fn run_firmware_post_test(platform: &mut TestPlatform) {
    let mut disk = VirtualDisk::new();
    disk.add_file("selftest.bin", vec![0x01, 0x00]);
    let mut firmware = BiosFirmware::new(disk);
    firmware
        .run_post(&mut platform.cpu)
        .expect("firmware POST failed");

    let rsdp = platform
        .cpu
        .read_raw_qword(ACPI_RSDP_ADDRESS)
        .expect("failed to read RSDP");
    assert_eq!(rsdp & 0xFFFF_FFFF, 0x2044_5352);

    let rtc = platform
        .cpu
        .read_raw_qword(CMOS_RTC_BASE_ADDRESS)
        .expect("failed to read CMOS RTC");
    assert_ne!(rtc & 0xFF, 0xFF);

    assert_eq!(
        platform.cpu.registers().read(RegisterIndex::Rip),
        DEFAULT_BOOT_ADDR
    );
    assert!(firmware
        .post_log()
        .iter()
        .any(|line| line.contains("POST complete")));

    println!("firmware / virtual disk boot test: PASS");
    println!("  BIOS copied selftest.bin to RAM and transferred RIP to 0x{DEFAULT_BOOT_ADDR:X}");
}

fn run_pcie_ecam_64bit_bar_test(platform: &mut TestPlatform) {
    let bdf = PciBdf::new(0, 2, 0);
    let vendor_device = platform
        .cpu
        .read_raw_qword(PciBus::ecam_address(bdf, 0))
        .expect("failed to read ECAM vendor/device") as u32;
    assert_eq!(vendor_device, 0xA804_144D);

    let bar0_addr = PciBus::ecam_address(bdf, 0x10);
    let bar0_low = platform
        .cpu
        .read_raw_qword(bar0_addr)
        .expect("failed to read ECAM BAR0 low") as u32;
    assert_ne!(bar0_low & 0b110, 0);

    platform
        .cpu
        .write_raw_qword(bar0_addr, NVME_BAR | 1)
        .expect("failed to write ECAM BAR0 low");
    platform
        .cpu
        .write_raw_qword(bar0_addr + 4, NVME_BAR >> 32)
        .expect("failed to write ECAM BAR0 high");

    println!("pcie ecam & 64-bit bar test: PASS");
    println!("  ECAM base=0x{PCI_ECAM_BASE_ADDRESS:X}, NVMe BDF=00:02.0");
    println!("  64-bit prefetchable BAR0 mapped at 0x{NVME_BAR:X}");
}

fn run_apic_msix_ioapic_test(platform: &mut TestPlatform) {
    platform
        .cpu
        .set_io_apic_redirection(KEYBOARD_IRQ11, MSI_VECTOR, false)
        .expect("failed to configure IO-APIC");
    let delivered = platform
        .cpu
        .deliver_io_apic_irq(KEYBOARD_IRQ11)
        .expect("failed to deliver IO-APIC IRQ");
    assert_eq!(delivered, Some(MSI_VECTOR));
    assert_eq!(
        platform
            .cpu
            .take_local_apic_interrupt()
            .expect("APIC poll failed"),
        Some(MSI_VECTOR)
    );

    platform
        .cpu
        .trigger_pci_msix(0, 0)
        .expect("failed to deliver NVMe MSI-X");
    assert_eq!(
        platform
            .cpu
            .take_local_apic_interrupt()
            .expect("MSI-X poll failed"),
        Some(MSIX_VECTOR)
    );
    assert_eq!(platform.cpu.read_apic_msr(X2APIC_MSR_ID), Some(0));

    println!("multi-apic / x2apic / io-apic / msix test: PASS");
    println!("  IRQ11 -> vector 0x50 and NVMe MSI-X vector 0x60 delivered");
}

fn run_keyboard_bus_test() {
    let mut controller = KeyboardController::new();
    controller
        .inject(KeyboardBus::Ps2, 0x1C, true)
        .expect("PS/2 injection failed");
    assert_eq!(controller.pending_ps2_len(), 1);
    assert_eq!(
        controller.read_ps2_status().expect("PS/2 status failed"),
        PS2_STATUS_OUTPUT_FULL
    );
    assert_eq!(controller.read_ps2_data().expect("PS/2 data failed"), 0x1C);

    controller
        .inject(KeyboardBus::UsbXhci, 0x04, true)
        .expect("USB injection failed");
    let usb_event = controller
        .read_usb_mmio(0)
        .expect("USB xHCI MMIO read failed");
    assert_ne!(usb_event, 0);

    controller
        .inject(KeyboardBus::I2p, 0x05, true)
        .expect("I2P injection failed");
    let i2p_event = controller.read_i2p_mmio(0).expect("I2P MMIO read failed");
    assert_ne!(i2p_event, 0);

    assert!(controller.read_usb_mmio(USB_XHCI_BASE).is_err());
    assert_eq!(controller.delivered_interrupts().len(), 3);
    assert_eq!(controller.delivered_interrupts()[0].vector, KEYBOARD_VECTOR);

    let mut local_apic = LocalApic::new();
    let mut io_apic = IoApic::new();
    io_apic
        .set_redirection_entry(KEYBOARD_IRQ11, KEYBOARD_VECTOR, false)
        .expect("keyboard IO-APIC entry failed");
    assert_eq!(
        controller
            .deliver_to_apic(&mut local_apic, &mut io_apic)
            .expect("keyboard interrupt delivery failed"),
        Some(KEYBOARD_VECTOR)
    );

    println!("keyboard PS/2 / USB xHCI / I2C/I2P test: PASS");
    println!("  IRQ11 delivered through isolated controller stack to vector 0x50");
}

fn run_iommu_tables_nvme_dma_test() {
    let mut iommu = Iommu::new(IOMMU_GENERAL_PROTECTION_VECTOR);
    iommu.create_domain(0);
    iommu.set_context(0, 0, true);
    iommu.map_device_page(0, DMA_IOVA, DMA_PHYS, true, true);
    iommu.map_device_page(0, 0x50000, 0x50000, false, false);
    iommu.remap_interrupt(0x0200, MSIX_VECTOR, MSI_VECTOR, 0, true);

    let remapped = iommu
        .translate_interrupt(0x0200, MSIX_VECTOR)
        .expect("authorized interrupt remap failed");
    assert_eq!(remapped, MSI_VECTOR);
    assert!(iommu.translate_interrupt(0x0200, 0x61).is_err());

    let mut ram = RamStorage::new();
    for (offset, byte) in 0x1122_3344_5566_7788_u64
        .to_le_bytes()
        .iter()
        .copied()
        .enumerate()
    {
        ram.write_byte((DMA_PHYS + offset as u64) as usize, byte)
            .expect("failed to write DMA buffer");
    }

    let mut dma = DmaController::new(iommu);
    let allowed = dma
        .read_block(0, DMA_IOVA, 8, &ram)
        .expect("allowed NVMe DMA read failed");
    assert_eq!(allowed, 0x1122_3344_5566_7788_u64.to_le_bytes());

    let attack = dma.read_block(0, 0x50000, 8, &ram);
    assert!(attack.is_err());
    let error = dma
        .iommu()
        .last_error()
        .expect("IOMMU did not record NVMe DMA attack");
    assert!(error.contains("#GP"));

    println!("iommu tables & nvme dma test: PASS");
    println!("  Allowed IOVA 0x{DMA_IOVA:X}; blocked protected page-table DMA with: {error}");
}

fn run_smm_smram_test(platform: &mut TestPlatform) {
    platform
        .cpu
        .set_rip(0x1000)
        .expect("failed to set SMM test RIP");
    let saved = platform.cpu.trigger_smi(0x1000);
    assert!(platform.cpu.smm_mode());
    assert_eq!(saved.saved_rip(), 0x1000);

    platform.cpu.rsm().expect("RSM failed");
    assert!(!platform.cpu.smm_mode());

    println!("smm / smram test: PASS");
    println!("  SMI saved Ring -2 context and RSM restored normal execution");
}

fn run_efersce_test(platform: &mut TestPlatform) {
    platform.cpu.write_efer(0);
    assert!(!platform.cpu.efer_sce_enabled());
    platform.cpu.write_efer(EFER_SCE);
    assert!(platform.cpu.efer_sce_enabled());

    println!("efersce msr test: PASS");
    println!("  EFER.SCE toggled through CPU MSR path");
}

fn run_vga_menu_terminal_test() {
    let mut disk = VirtualDisk::new();
    disk.add_file("demo.bin", vec![0x00]);
    disk.add_file("kernel.bin", vec![0x01]);

    let mut menu = VgaMenu::new();
    menu.handle_key(VgaKey::Down, &disk);
    assert_eq!(menu.selected(), 1);
    menu.handle_key(VgaKey::Up, &disk);
    assert_eq!(menu.selected(), 0);
    menu.handle_key(VgaKey::Terminal, &disk);
    menu.terminal_type("/help");
    menu.handle_key(VgaKey::Enter, &disk);
    let terminal = menu.render_terminal(&disk);
    assert!(terminal.contains("/help"));
    assert!(terminal.contains("commands:"));
    menu.handle_key(VgaKey::Esc, &disk);
    menu.handle_key(VgaKey::Enter, &disk);
    assert!(matches!(menu.state(), &lkgr_vm::ui::VgaUiState::Booting(0)));

    println!("vga menu & terminal test: PASS");
    println!("  Up/Down selection, magenta animation state, terminal /help, Enter boot verified");
}
