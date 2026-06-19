use crate::platform::firmware::VirtualDisk;

pub const COLOR_BLACK: u8 = 0;
pub const COLOR_BLUE: u8 = 1;
pub const COLOR_WHITE: u8 = 15;
pub const COLOR_MAGENTA: u8 = 13;
pub const COLOR_BRIGHT_MAGENTA: u8 = 209;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VgaKey {
    Up,
    Down,
    Enter,
    Terminal,
    Esc,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VgaUiState {
    Menu,
    Terminal,
    Booting(usize),
}

#[derive(Clone, Debug)]
pub struct VgaMenu {
    selected: usize,
    state: VgaUiState,
    terminal_history: Vec<String>,
    terminal_input: String,
    animation_phase: u8,
}

impl Default for VgaMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl VgaMenu {
    pub fn new() -> Self {
        Self {
            selected: 0,
            state: VgaUiState::Menu,
            terminal_history: Vec::new(),
            terminal_input: String::new(),
            animation_phase: 0,
        }
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn state(&self) -> &VgaUiState {
        &self.state
    }

    pub fn handle_key(&mut self, key: VgaKey, disk: &VirtualDisk) -> Option<usize> {
        let files = disk.list_bin_files();
        match self.state {
            VgaUiState::Menu => {
                self.animation_phase = self.animation_phase.wrapping_add(1);
                match key {
                    VgaKey::Up if !files.is_empty() => {
                        self.selected = if self.selected == 0 {
                            files.len() - 1
                        } else {
                            self.selected - 1
                        };
                    }
                    VgaKey::Down if !files.is_empty() => {
                        self.selected = (self.selected + 1) % files.len();
                    }
                    VgaKey::Enter => {
                        if !files.is_empty() {
                            let selected = self.selected.min(files.len() - 1);
                            self.state = VgaUiState::Booting(selected);
                            return Some(selected);
                        }
                    }
                    VgaKey::Terminal => {
                        self.state = VgaUiState::Terminal;
                        self.terminal_history
                            .push("$ rubusvm terminal ready".to_string());
                    }
                    VgaKey::Esc => {}
                    VgaKey::Up | VgaKey::Down => {}
                }
            }
            VgaUiState::Terminal => match key {
                VgaKey::Esc => self.state = VgaUiState::Menu,
                VgaKey::Enter => {
                    let command = self.terminal_input.trim().to_string();
                    if !command.is_empty() {
                        self.terminal_history.push(format!("&$> {command}"));
                        self.terminal_history
                            .push(self.run_terminal_command(&command, disk));
                    }
                    self.terminal_input.clear();
                }
                VgaKey::Up | VgaKey::Down => {}
                VgaKey::Terminal => {}
            },
            VgaUiState::Booting(_) => {}
        }
        None
    }

    pub fn terminal_type(&mut self, text: &str) {
        self.terminal_input.push_str(text);
    }

    pub fn render_menu(&self, disk: &VirtualDisk) -> String {
        let files = disk.list_bin_files();
        let mut output = String::new();
        output.push_str("\x1b[2J\x1b[H");
        output.push_str("╔════════════════════════════════════════════╗\n");
        output.push_str("║        RUBUSVM BIOS VGA BOOT MENU          ║\n");
        output.push_str("╠════════════════════════════════════════════╣\n");
        if files.is_empty() {
            output.push_str("║  no .bin images on virtual disk              ║\n");
        } else {
            for (index, file) in files.iter().enumerate() {
                if index == self.selected && self.state == VgaUiState::Menu {
                    let phase = self.animation_phase % 2;
                    if phase == 0 {
                        output.push_str(&format!("║  \x1b[38;5;209m> {file:<36}\x1b[0m ║\n"));
                    } else {
                        output.push_str(&format!("║  \x1b[38;5;199m> {file:<36}\x1b[0m ║\n"));
                    }
                } else {
                    output.push_str(&format!("║    {file:<36} ║\n"));
                }
            }
        }
        output.push_str("╠════════════════════════════════════════════╣\n");
        output.push_str("║  Up/Down: select  Enter: boot  T: terminal ║\n");
        output.push_str("║  PS/2 0x60/0x64 | USB xHCI | I2C/I2P      ║\n");
        output.push_str("╚════════════════════════════════════════════╝\n");
        output
    }

    pub fn render_terminal(&self, disk: &VirtualDisk) -> String {
        let mut output = String::new();
        output.push_str("\x1b[2J\x1b[H");
        output.push_str("\x1b[38;5;46m┌─ RubusVM Virtual Terminal ─────────────────┐\x1b[0m\n");
        for line in &self.terminal_history {
            output.push_str(&format!("│ {line:<43}│\n"));
        }
        output.push_str(&format!(
            "│ &$> {}\x1b[38;5;46m█\x1b[0m{:<39}│\n",
            self.terminal_input, ""
        ));
        output.push_str("└──────────────────────────────────────────────┘\n");
        output.push_str("loaded .bin files: ");
        output.push_str(&disk.list_bin_files().join(", "));
        if disk.list_bin_files().is_empty() {
            output.push_str("none");
        }
        output.push('\n');
        output
    }

    pub fn render(&self, disk: &VirtualDisk) -> String {
        match self.state {
            VgaUiState::Menu => self.render_menu(disk),
            VgaUiState::Terminal => self.render_terminal(disk),
            VgaUiState::Booting(selected) => {
                let files = disk.list_bin_files();
                let selected_file = files.get(selected).copied().unwrap_or("selected image");
                format!(
                    "\x1b[2J\x1b[HRubusVM BIOS: booting {selected_file}\nPOST complete, RIP transfer in progress...\n"
                )
            }
        }
    }

    fn run_terminal_command(&self, command: &str, disk: &VirtualDisk) -> String {
        let normalized = command.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "/help" => "commands: /help, /disks, /irq, /settings, /post, /exit".to_string(),
            "/disks" => {
                let files = disk.list_bin_files();
                if files.is_empty() {
                    "virtual disk: no .bin files".to_string()
                } else {
                    format!("virtual disk .bin files: {}", files.join(", "))
                }
            }
            "/irq" => "IRQ11 -> vector 0x50 via IO-APIC; PS/2, USB xHCI and I2C/I2P are isolated"
                .to_string(),
            "/settings" => {
                "CPU=x86_64, ACPI=RSDP/XSDT/FADT/MADT/DMAR, PCIe ECAM=0xE0000000, IOMMU=VT-d style"
                    .to_string()
            }
            "/post" => "POST: ACPI, APIC/x2APIC, IOMMU, TPM 2.0, MemoryMap, PCIe/NVMe, boot image"
                .to_string(),
            "/exit" => "terminal closed".to_string(),
            _ => format!("unknown command: {command}; type /help"),
        }
    }
}
