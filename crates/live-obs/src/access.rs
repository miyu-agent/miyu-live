//! OBS 的 WebSocket 服务开没开、端口、密码：读 OBS 自己的配置文件（`plugin_config/obs-websocket/config.json`）。
//!
//! 文件里认三格：`server_enabled`、`server_port`、`server_password`。`auth_required` 不看：要不要密码以服务打招呼时说的为准。

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use serde_json::Value;

/// 没写端口时的端口。
pub const PORT: u16 = 4455;
/// 从 OBS 的配置目录往下到这个文件。
const FILE: [&str; 4] = [
    "obs-studio",
    "plugin_config",
    "obs-websocket",
    "config.json",
];

/// 服务的端口和密码。调试输出不打印密码。
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    /// 端口（只连本机）。
    pub port: u16,
    password: Option<String>,
}

impl Access {
    /// 端口 `port`，密码 `password`（空的当没有）。
    #[must_use]
    pub fn new(port: u16, password: Option<&str>) -> Access {
        Access {
            port,
            password: password
                .filter(|password| !password.is_empty())
                .map(str::to_string),
        }
    }

    pub(crate) fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let password = match self.password {
            Some(_) => "<hidden>",
            None => "<none>",
        };
        f.debug_struct("Access")
            .field("port", &self.port)
            .field("password", &password)
            .finish()
    }
}

/// 找到了什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// 没有这个文件，或者读不懂：没有装 OBS、没有打开过。
    Missing,
    /// 有，服务没有打开。
    Off,
    /// 服务打开了。
    On(Access),
}

/// 去哪里找。测试里换成假的。
pub trait Finder: Send + Sync {
    /// 现在是什么样；每次现看，人刚在 OBS 里打开服务的马上看得到。
    fn find(&self) -> Found;
}

impl Finder for std::sync::Arc<dyn Finder> {
    fn find(&self) -> Found {
        self.as_ref().find()
    }
}

/// 从 OBS 的配置文件里找：几个位置照先后，头一个服务打开了的算数。
pub struct ConfigFiles(Vec<PathBuf>);

impl ConfigFiles {
    /// 这台机器上 OBS 放配置的几个位置。
    #[must_use]
    pub fn standard() -> ConfigFiles {
        ConfigFiles(places(std::env::consts::OS, &|name| std::env::var_os(name)))
    }

    /// 只看这几个文件。
    #[must_use]
    pub fn at(files: Vec<PathBuf>) -> ConfigFiles {
        ConfigFiles(files)
    }
}

impl Finder for ConfigFiles {
    fn find(&self) -> Found {
        let mut best = Found::Missing;
        for file in &self.0 {
            match std::fs::read_to_string(file).ok().as_deref().map(parse) {
                Some(Found::On(access)) => return Found::On(access),
                Some(Found::Off) => best = Found::Off,
                Some(Found::Missing) | None => {}
            }
        }
        best
    }
}

/// 系统 `os`（`std::env::consts::OS` 的写法）上的几个位置，环境变量从 `env` 读。Linux 上连 Flatpak 装的一起看。
fn places(os: &str, env: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let dir = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let home = dir(if os == "windows" {
        "USERPROFILE"
    } else {
        "HOME"
    });
    let under = |rest: &str| home.as_ref().map(|home| home.join(rest));
    let roots = match os {
        "windows" => vec![dir("APPDATA").or_else(|| under("AppData/Roaming"))],
        "macos" => vec![under("Library/Application Support")],
        _ => vec![
            dir("XDG_CONFIG_HOME").or_else(|| under(".config")),
            under(".var/app/com.obsproject.Studio/config"),
        ],
    };
    roots
        .into_iter()
        .flatten()
        .map(|root| FILE.iter().fold(root, |path, part| path.join(part)))
        .collect()
}

/// 读一份配置文件。
fn parse(text: &str) -> Found {
    let Ok(config) = serde_json::from_str::<Value>(text) else {
        return Found::Missing;
    };
    if config["server_enabled"] != true {
        return Found::Off;
    }
    let port = config["server_port"]
        .as_u64()
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
        .unwrap_or(PORT);
    Found::On(Access::new(port, config["server_password"].as_str()))
}

#[cfg(test)]
mod tests;
