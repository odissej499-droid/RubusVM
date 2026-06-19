use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchMode {
    Direct,
    Interactive,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliConfig {
    pub cpu: String,
    pub mode: LaunchMode,
    pub bin: Option<PathBuf>,
    pub disk: Option<PathBuf>,
    pub verbose: bool,
    pub self_test: bool,
}

impl Default for CliConfig {
    fn default() -> Self {
        Self {
            cpu: "x86_64".to_string(),
            mode: LaunchMode::Interactive,
            bin: None,
            disk: None,
            verbose: false,
            self_test: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CliError {
    MissingValue(String),
    UnknownFlag(String),
    InvalidValue { flag: String, value: String },
    UnsupportedCpu(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingValue(flag) => write!(formatter, "flag --{flag} requires a value"),
            Self::UnknownFlag(flag) => write!(formatter, "unknown flag --{flag}"),
            Self::InvalidValue { flag, value } => {
                write!(formatter, "invalid value for --{flag}: {value}")
            }
            Self::UnsupportedCpu(cpu) => write!(formatter, "unsupported CPU architecture: {cpu}"),
        }
    }
}

impl std::error::Error for CliError {}

pub fn parse_args<I, S>(args: I) -> Result<CliConfig, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut config = CliConfig::default();
    let mut tokens = args
        .into_iter()
        .map(Into::into)
        .filter(|token| !token.trim().is_empty())
        .peekable();

    while let Some(token) = tokens.next() {
        if !token.starts_with('-') {
            return Err(CliError::UnknownFlag(token));
        }

        let flag = normalize_flag(&token);
        match flag.as_str() {
            "cpu" => {
                let value = next_value(&mut tokens, &flag)?;
                let cpu = value.to_ascii_lowercase();
                if cpu != "x86_64" {
                    return Err(CliError::UnsupportedCpu(cpu));
                }
                config.cpu = cpu;
            }
            "mode" => {
                let value = next_value(&mut tokens, &flag)?;
                config.mode = match value.to_ascii_lowercase().as_str() {
                    "direct" => LaunchMode::Direct,
                    "interactive" => LaunchMode::Interactive,
                    _ => return Err(CliError::InvalidValue { flag, value }),
                };
            }
            "bin" => {
                let value = next_value(&mut tokens, &flag)?;
                config.bin = Some(PathBuf::from(value));
            }
            "disk" => {
                let value = next_value(&mut tokens, &flag)?;
                config.disk = Some(PathBuf::from(value));
            }
            "verbose" | "v" => config.verbose = true,
            "self-test" | "self_test" | "test" => config.self_test = true,
            "help" | "h" => {
                println!("{}", help_text());
                std::process::exit(0);
            }
            _ => return Err(CliError::UnknownFlag(flag)),
        }
    }

    Ok(config)
}

fn normalize_flag(flag: &str) -> String {
    flag.trim().trim_start_matches('-').to_ascii_lowercase()
}

fn next_value<I>(tokens: &mut std::iter::Peekable<I>, flag: &str) -> Result<String, CliError>
where
    I: Iterator<Item = String>,
{
    let value = tokens
        .next()
        .ok_or_else(|| CliError::MissingValue(flag.to_string()))?;
    if value.starts_with('-') {
        return Err(CliError::MissingValue(flag.to_string()));
    }
    Ok(value)
}

pub fn help_text() -> String {
    concat!(
        "RubusVM CLI\n",
        "  --cpu x86_64             CPU architecture (only x86_64)\n",
        "  --mode direct            copy --bin into RAM and transfer control via BIOS\n",
        "  --mode interactive       open VGA menu when --bin is absent\n",
        "  --bin path/to/image.bin  boot image for direct mode\n",
        "  --disk path/to/disk      optional virtual disk directory or image\n",
        "  --verbose                print POST and launch diagnostics\n",
        "  --self-test              run total hardware self-test and exit\n",
        "\n",
        "Examples:\n",
        "  lkgr_vm --mode direct --bin ./my_code.bin\n",
        "  lkgr_vm --mode interactive\n",
        "  lkgr_vm --cpu x86_64 --mode direct --bin ./kernel.bin\n",
    )
    .to_string()
}
