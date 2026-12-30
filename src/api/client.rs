#![allow(
    clippy::cast_possible_truncation,
    reason = "浮点取整与窄化发生在坐标、像素和桶下标上，输入已由 1e4 级尺寸与 ±180° 坐标界定"
)]
#![allow(
    clippy::format_collect,
    reason = "逐段拼接是为了和真机报文对齐，不是通用格式化"
)]
#![allow(
    clippy::needless_raw_string_hashes,
    reason = "原有 raw string 的井号是既有代码，改掉会牵动无关行"
)]

//! 协议客户端：设备指纹、请求头签名、收发与解密。
//!
//! 一次请求的完整形态：
//!
//! ```text
//! 设备头 + timeStamp + nonce + uid + token
//!   → tokenSign   = MD5(排序拼接 + 盐)
//!   → headerSign  = seal(上述全部头组成的 JSON)   ← 注意：是把 header 自身加密
//!   → body        = seal(业务 JSON)
//! ```
//!
//! `headerSign` 不是签名而是加密信封，这点最容易搞错。见 `crypto::envelope`。

use serde_json::Value;

use crate::crypto::envelope::{SessionKeys, seal};
use crate::crypto::{SignFields, decrypt, sign::token_sign};
use crate::error::{Error, ErrorKind};
use sha2::{Digest, Sha256};

/// 可选硬件标识头的开关。
///
/// **默认发空串**——7.4.21 的 `HttpUtil.getHeaderMap` 里这五个是硬编码的：
///
/// ```java
/// arrayMap2.put("IMEI", "");
/// arrayMap2.put("androidId", "");
/// arrayMap2.put("blMac", "");
/// arrayMap2.put("wifiMac", "");
/// arrayMap2.put("CustomDeviceId", "");
/// ```
///
/// 注意 `CustomDeviceId` 也在内：方法前面虽然 `Utils.OoooOo0(context, ...)`
/// 生成过一个值存进缓存，但最后 put 进头的仍是 `""`。
///
/// 要发派生假值做对照时设 `device.hw_headers = "derived"`（env
/// `PACE_DEVICE_HW_HEADERS=derived`）。
fn hw_id(value: &str) -> String {
    match crate::config::global().device.hw_headers {
        crate::config::HwHeaders::Derived => value.to_string(),
        crate::config::HwHeaders::Empty => String::new(),
    }
}

/// IMEI 的 Luhn 校验位。
///
/// 从右往左数第二位开始，每隔一位翻倍，超过 9 就减 9 再求和；校验位是
/// 让总和被 10 整除的那个数字。前 14 位传入，返回第 15 位。
fn luhn_check_digit(body: &[u8]) -> u8 {
    let mut sum: u32 = 0;
    for (i, d) in body.iter().rev().enumerate() {
        let mut v = u32::from(*d);
        if i % 2 == 0 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    ((10 - sum % 10) % 10) as u8
}

/// 设备指纹。首次运行随机生成后应持久化，否则容易被判为异常设备。
#[derive(Debug, Clone)]
pub struct DeviceProfile {
    /// App 版本号，要和服务端校验的那一套对得上。
    pub app_version: String,
    /// 物理分辨率，形如 `1080x2400`。
    pub physic_pixel: String,
    /// 逻辑分辨率。
    pub logic_pixel: String,
    /// 是否 root：`0` / `1`。
    pub is_root: String,
    /// 系统类型（`android`）。
    pub os_type: String,
    /// `SoC` 型号，对应机型表里的 `soc`。
    pub cpu_model: String,
    /// 设备名（`Pixel 6` 这类）。
    pub device_name: String,
    /// 设备唯一 id。
    pub device_id: String,
    /// 系统版本（`13`）。
    pub os_version: String,
    /// 请求头里的 UA。
    pub user_agent: String,
    /// 安卓安装 ID：真机是 16 位小写 hex。
    ///
    /// 真机这八项是从系统 API 直接读的，服务端把它们当设备指纹的一部分。
    /// 「缺失会被打上来源可疑标记」这条**没有证据**——既没有客户端逻辑、
    /// 也没有回执或对照实验支撑，只有同类工具的口头经验（issue #17 还给了
    /// 反例：官方客户端这些请求头常为空串）。按未验证假设处理，别当协议规则。
    pub android_id: String,
    /// 蓝牙 MAC（大写下划线分隔以外的常见形式）。
    pub bl_mac: String,
    /// Wi-Fi MAC。
    pub wifi_mac: String,
    /// 设备 IMEI。协议允许空串，但真机读得到。
    pub imei: String,
    /// App 安装时间（毫秒）。必须跨请求稳定，每次变等于自报改机。
    pub app_install_time: i64,
    /// App 上次更新时间（毫秒）。
    pub app_update_time: i64,
    /// 厂商自定义设备 ID。
    pub custom_device_id: String,
}

impl DeviceProfile {
    /// 按账号隔离设备标识的构造。
    ///
    /// `scope` 传账号 uid（或手机号）：同一个账号永远拿到同一个 `device_id`，
    /// 不同账号拿到不同的，避免被按设备聚合。
    #[must_use]
    pub fn for_account(scope: &str) -> Self {
        Self::for_account_in(&crate::api::session::home_dir(), scope)
    }

    /// 同上，但 HOME 基目录由调用方指定（测试注入隔离目录用）。
    pub(crate) fn for_account_in(base: &std::path::Path, scope: &str) -> Self {
        let device_id = persistent_device_id_in(base, scope);
        let mut d = Self {
            device_id: device_id.clone(),
            ..Self::base()
        };
        // 账号级机型：设了就发 SoC 型号，没设仍然是 ABI（与历史行为一致）。
        // device_id 不参与这次计算，所以换机型不会换设备。
        d.cpu_model = resolve_cpu_model(device_model_in(base, scope).as_deref());
        d.fill_derived_identity(&device_id);
        d
    }

    /// 不隔离的默认构造，但 HOME 基目录由调用方指定。
    pub(crate) fn default_in(base: &std::path::Path) -> Self {
        Self::for_account_in(base, "")
    }

    /// 由 `device_id` 派生其余设备标识。
    ///
    /// 全部是对 `device_id` 的确定性派生，所以同一账号每次跑都完全一致——
    /// 真机这些值从系统 API 读，一年都不会变；每次提交都换一茬等于自报
    /// 改机。安装时间用一个落在合理区间的固定值，也不用当前时间。
    fn fill_derived_identity(&mut self, seed: &str) {
        let h = |salt: &str| -> String {
            let mut hasher = Sha256::new();
            hasher.update(seed.as_bytes());
            hasher.update(salt.as_bytes());
            hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        };
        // 安卓 android_id 是 16 位小写 hex
        self.android_id = h("android_id")[..16].to_string();
        self.custom_device_id = h("custom")[..32].to_string();
        // MAC 取本地管理地址（首字节 bit1 置 1），同时清掉组播位（bit0）——
        // 单播网卡的合法 MAC 首字节必为偶数。不对应真实网卡。
        let mac = |salt: &str, sep: &str| -> String {
            let x = h(salt);
            let bytes: Vec<String> = (0..6)
                .map(|i| {
                    format!(
                        "{:02x}",
                        u8::from_str_radix(&x[i * 2..i * 2 + 2], 16).unwrap_or(0)
                    )
                })
                .collect();
            let mut b = bytes.clone();
            if let Ok(v) = u8::from_str_radix(&b[0], 16) {
                b[0] = format!("{:02x}", (v & 0xfe) | 0x02);
            }
            b.join(sep)
        };
        self.wifi_mac = mac("wifi", ":");
        self.bl_mac = mac("bt", ":");
        // IMEI：15 位数字 = TAC 8 位 + 序列号 6 位 + Luhn 校验位 1 位。
        //
        // 原来取 15 个数字再加 "86" 前缀，`0<13` 只补不截，得到 17 位——
        // 任何长度或 Luhn 校验面前都是非法值（issue #16）。这里前 14 位
        // 固定以 "86" 开头，其余从摘要取，最后一位按 Luhn 算出来。
        let mut body: Vec<u8> = vec![8, 6];
        body.extend(
            h("imei")
                .chars()
                .filter_map(|c| c.to_digit(10))
                .take(12)
                .map(|d| d as u8),
        );
        while body.len() < 14 {
            body.push(0);
        }
        let check = luhn_check_digit(&body);
        self.imei = body
            .iter()
            .chain(std::iter::once(&check))
            .map(std::string::ToString::to_string)
            .collect();
        // 安装/更新时间：从 device_id 派生一个落在 2023-2024 的固定时刻
        let base = 1_690_000_000_000i64; // 2023-07
        let off: i64 = i64::from(u32::from_str_radix(&h("inst")[..8], 16).unwrap_or(0));
        self.app_install_time = base + off % (180 * 86_400_000);
        self.app_update_time = self.app_install_time + off % (7 * 86_400_000);
    }

    /// 不隔离的默认构造（单账号 / CLI 用）。
    fn base() -> Self {
        Self {
            device_id: String::new(),
            // 真机装的就是这个版本（7.4.20 / code 411，2026-11 从设备上取）。
            // 发旧版本号等于自报「用老客户端」，服务端的版本校验会直接看出来。
            // 需要对照实验时用配置 device.app_version（env PACE_APP_VERSION）覆盖。
            app_version: crate::config::global().device.app_version.clone(),
            physic_pixel: "1080x2400".into(),
            logic_pixel: "393x873".into(),
            is_root: "0".into(),
            os_type: "0".into(),
            cpu_model: crate::api::device_table::cpu_model(),
            device_name: "Android Device".into(),
            os_version: "13".into(),
            user_agent: "okhttp/4.12.0".into(),
            android_id: String::new(),
            bl_mac: String::new(),
            wifi_mac: String::new(),
            imei: String::new(),
            app_install_time: 0,
            app_update_time: 0,
            custom_device_id: String::new(),
        }
    }
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self::default_in(&crate::api::session::home_dir())
    }
}

/// UUID v4 格式字符串。
///
/// `nonce` 与登录 session 都要求这个格式（36 字符、带横线）。
/// 早先误用 32 位裸 hex，导致 `checkGeeUse` 返回 HTTP 200 + 空 body。
#[must_use]
pub fn uuid_v4() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    let mut b = [0u8; 16];
    rng.fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

/// 设备标识文件路径：`<base>/.pace-forge-device-id[-<scope 摘要>]`。
///
/// 注意它**不在** `<base>/.pace-forge/` 目录里，而是与数据目录同级的隐藏
/// 文件——早期版本就是这么放的，改了会让所有老用户被判成新设备（10121）。
///
/// **纯路径计算，不碰磁盘。** 测试用它把路径注入到一次性临时目录。
/// 账号级机型配置文件：`<base>/.pace-forge-device-model-<hash>`，内容是
/// model code（或平台代号）一行纯文本，空表示不指定（cpuModel 发 ABI）。
///
/// 为什么按账号而不是环境变量：`PACE_*` 是**进程级**的，Web 多账号会共用
/// 同一个机型，等于所有账号同一台手机；而设备身份本来就该一账号一台。
pub(crate) fn device_model_path_in(base: &std::path::Path, scope: &str) -> std::path::PathBuf {
    let name = if scope.is_empty() {
        ".pace-forge-device-model".to_string()
    } else {
        format!(".pace-forge-device-model-{}", short_hash(scope))
    };
    base.join(name)
}

/// 读账号级机型。没有配置文件、或文件里是空串都返回 `None`。
pub(crate) fn device_model_in(base: &std::path::Path, scope: &str) -> Option<String> {
    let raw = std::fs::read_to_string(device_model_path_in(base, scope)).ok()?;
    let t = raw.trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}

/// 写账号级机型。`None` 或空串表示清掉（回到 ABI）。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn save_account_model(scope: &str, model: Option<&str>) -> Result<(), Error> {
    let base = crate::api::session::home_dir();
    save_account_model_in(&base, scope, model)
}

pub(crate) fn save_account_model_in(
    base: &std::path::Path,
    scope: &str,
    model: Option<&str>,
) -> Result<(), Error> {
    let path = device_model_path_in(base, scope);
    match model.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => crate::api::session::write_file_private(&path, m.as_bytes()),
        None => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(ErrorKind::client(format!(
                "清机型配置失败 {}: {e}",
                path.display()
            ))),
        },
    }
}

/// 当前账号的机型配置（给 Web 界面显示用）。
#[must_use]
pub fn account_model(scope: &str) -> Option<String> {
    device_model_in(&crate::api::session::home_dir(), scope)
}

/// 机型 code / 平台代号 → 实际发出去的 cpuModel。查不到就是 ABI。
pub fn resolve_cpu_model(model: Option<&str>) -> String {
    model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .and_then(|m| {
            crate::api::device_table::soc_for_model(m)
                .or_else(|| crate::api::device_table::soc_for_platform(m).map(str::to_string))
        })
        .unwrap_or_else(|| crate::api::device_table::ABI_FALLBACK.to_string())
}

pub(crate) fn device_id_path_in(base: &std::path::Path, scope: &str) -> std::path::PathBuf {
    let name = if scope.is_empty() {
        ".pace-forge-device-id".to_string()
    } else {
        format!(".pace-forge-device-id-{}", short_hash(scope))
    };
    base.join(name)
}

/// 把设备号写回 `<base>/.pace-forge-device-id[-<scope>]`（迁移包导入用）。
///
/// 只接受 32 位十六进制：迁移包是可编辑的文本，别的形态写进去只会让服务端
/// 判「设备非法」，还不如当场报错。
pub(crate) fn write_device_id_in(
    base: &std::path::Path,
    scope: &str,
    id: &str,
) -> Result<(), Error> {
    let t = id.trim();
    if t.len() != 32 || !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(crate::error::ErrorKind::client(format!(
            "设备号必须是 32 位十六进制，收到 {t:?}"
        )));
    }
    let path = device_id_path_in(base, scope);
    crate::api::session::write_file_private(&path, t.as_bytes())
}

/// 同上，但 HOME 基目录由调用方指定（测试注入隔离目录用）。
///
/// 写盘走 `session::write_file_private`：父目录不存在时自己建（`$HOME` 正常
/// 一定存在，但不把「环境一定对」当假设），权限收紧到 0600。
pub(crate) fn persistent_device_id_in(base: &std::path::Path, scope: &str) -> String {
    let path = device_id_path_in(base, scope);

    if let Ok(s) = std::fs::read_to_string(&path) {
        let t = s.trim().to_string();
        if t.len() == 32 && t.chars().all(|c| c.is_ascii_hexdigit()) {
            return t;
        }
    }

    // One-time migration (#101/#102): before per-account scoping, every login
    // used the default device file. Upgrading must not silently swap the
    // device for the account that owns it -- the server reads that as a new
    // phone and answers 10121. The first account to log in after the upgrade
    // inherits the default device (a marker file records the claim); later
    // accounts get fresh ones on purpose, because copying the same id to
    // every account would re-create the shared-device signal that batch
    // review looks at. Orphan uid-scoped files left by the old buggy path
    // are ignored -- they never were a stable device either.
    if !scope.is_empty()
        && let Some(id) = read_device_file(&device_id_path_in(base, ""))
        && claim_migration_marker(base)
    {
        if let Err(e) = crate::api::session::write_file_private(&path, id.as_bytes()) {
            eprintln!("[client] 设备标识迁移写盘失败 {}: {e}", path.display());
            // 写不进去就把刚占的 marker 撤掉，下次启动还能重试迁移。留着它的话
            // 下次会直接生成全新 device_id，服务端判「换设备」撞 10121。
            if let Err(rm) = std::fs::remove_file(migration_marker_path(base)) {
                eprintln!("[client] 撤回迁移标记失败: {rm}");
            }
        }
        return id;
    }

    let id = random_hex32();
    // 写盘失败不能阻断本次运行，但必须落一条告警：静默丢掉的话，下次启动
    // 读不到文件会另换随机 device_id，服务端判「新设备」撞 10121。
    if let Err(e) = crate::api::session::write_file_private(&path, id.as_bytes()) {
        eprintln!("[client] 设备标识写盘失败 {}: {e}", path.display());
    }
    id
}

/// Claim the one-time migration, atomically.
///
/// Two accounts logging in at the same moment (login-all, or a console request
/// landing while the CLI runs) must not both inherit the default device. The
/// marker is created with `create_new`, so exactly one caller wins; everyone
/// else generates a fresh id. A marker that already exists means the default
/// device has been handed out and must never be handed out again.
fn migration_marker_path(base: &std::path::Path) -> std::path::PathBuf {
    base.join(".pace-forge-device-migrated")
}

fn claim_migration_marker(base: &std::path::Path) -> bool {
    let marker = migration_marker_path(base);
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)
    {
        Ok(mut f) => {
            use std::io::Write;
            let _ = f.write_all(b"1");
            true
        }
        Err(_) => false,
    }
}

/// Read a device file, returning `None` unless it holds a valid 32-hex id.
fn read_device_file(path: &std::path::Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    let t = s.trim().to_string();
    (t.len() == 32 && t.chars().all(|c| c.is_ascii_hexdigit())).then_some(t)
}

/// 8 位十六进制摘要，用来给每个账号派生一个独立的设备文件。
fn short_hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    let d = h.finalize();
    format!("{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3])
}

fn random_hex32() -> String {
    use rand::RngExt;
    let mut rng = rand::rng();
    (0..32)
        .map(|_| format!("{:x}", rng.random_range(0..16u8)))
        .collect()
}

/// 鉴权凭据。
#[derive(Debug, Clone, Default)]
pub struct Credentials {
    /// 用户 id。
    pub uid: Option<String>,
    /// 登录 token。
    pub token: Option<String>,
    /// 会话标识。
    pub unid: Option<String>,
}

/// 协议客户端。
#[derive(Clone)]
pub struct Client {
    /// 设备指纹，随每个请求发出。
    pub device: DeviceProfile,
    /// 鉴权凭据，未登录时全空。
    pub creds: Credentials,
    /// 强制验签。
    ///
    /// 默认**关**：服务端的签名格式与 `@ApiCrypto` 注解的四个开关绑定，
    /// 部分接口（如 datapoint 埋点）返回明文、无 `s` 字段。强制验签会让这些
    /// 接口整体失败。已用 Python 实现实测确认：不验签时三个接口全部 error=10000。
    /// 需要完整性保证时再打开。
    pub require_signature: bool,
    /// HTTP 客户端（带代理、超时、证书配置）。
    pub agent: ureq::Agent,
}

impl Client {
    /// 按设备指纹建一个未登录的客户端。
    #[must_use]
    pub fn new(device: DeviceProfile) -> Self {
        Self {
            device,
            creds: Credentials::default(),
            require_signature: false,
            // 提交链路统一从这里建 agent：设了 PACE_EGRESS_PROXY 就走代理，
            // 没设与以前逐字节等价。见 api/egress.rs 顶部说明。
            agent: crate::api::egress::agent(std::time::Duration::from_secs(20)),
        }
    }

    /// 当前凭据的只读引用（未登录时为 `None`）。
    #[must_use]
    pub fn credentials(&self) -> Option<&Credentials> {
        if self.creds.uid.is_some() || self.creds.token.is_some() {
            Some(&self.creds)
        } else {
            None
        }
    }

    /// 带上凭据（builder 风格）。
    #[must_use]
    pub fn with_credentials(mut self, creds: Credentials) -> Self {
        self.creds = creds;
        self
    }

    /// 组装请求头，返回 (headers, headerSign 会话)。
    ///
    /// `headerSign` 的会话密钥必须保留——响应是用它解密的。
    fn build_headers(&self) -> Result<(Vec<(String, String)>, SessionKeys), Error> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| ErrorKind::client(format!("系统时间异常: {e}")))?
            .as_millis() as u64;
        let nonce = uuid_v4();

        let mut headers: Vec<(String, String)> = vec![
            ("Accept".into(), "application/json".into()),
            ("Content-Type".into(), "application/json".into()),
            ("appVersion".into(), self.device.app_version.clone()),
            ("physicPixel".into(), self.device.physic_pixel.clone()),
            ("logicPixel".into(), self.device.logic_pixel.clone()),
            ("isRoot".into(), self.device.is_root.clone()),
            ("osType".into(), self.device.os_type.clone()),
            ("cpuModel".into(), self.device.cpu_model.clone()),
            ("deviceName".into(), self.device.device_name.clone()),
            ("DeviceId".into(), self.device.device_id.clone()),
            ("osVersion".into(), self.device.os_version.clone()),
            ("User-Agent".into(), self.device.user_agent.clone()),
            ("timeStamp".into(), now_ms.to_string()),
            ("nonce".into(), nonce),
            // 可选硬件标识：默认发空串，与官方客户端一致（issue #17 的 59 条
            // 请求里五项全空，7.4.21 也是硬编码 ""）。要发派生假值做对照时
            // 设 PACE_DEVICE_HW_HEADERS=derived，五个头（含 CustomDeviceId）
            // 一起发派生值；DeviceId 不动（它是设备锁）。
            ("androidId".into(), hw_id(&self.device.android_id)),
            ("blMac".into(), hw_id(&self.device.bl_mac)),
            ("wifiMac".into(), hw_id(&self.device.wifi_mac)),
            ("IMEI".into(), hw_id(&self.device.imei)),
            (
                "appInstallTime".into(),
                self.device.app_install_time.to_string(),
            ),
            (
                "appUpdateTime".into(),
                self.device.app_update_time.to_string(),
            ),
            // CustomDeviceId 也是客户端自造值，真机 HAR 里同样是空串
            // （issue #17：59/59）。跟着硬件头开关一起清。
            (
                "CustomDeviceId".into(),
                hw_id(&self.device.custom_device_id),
            ),
        ];
        if let Some(uid) = &self.creds.uid {
            headers.push(("uid".into(), uid.clone()));
        }
        if let Some(token) = &self.creds.token {
            headers.push(("token".into(), token.clone()));
        }

        // tokenSign
        let sign_fields: SignFields = vec![
            ("timeStamp".into(), Some(now_ms.to_string())),
            (
                "token".into(),
                Some(self.creds.token.clone().unwrap_or_default()),
            ),
            (
                "uid".into(),
                Some(self.creds.uid.clone().unwrap_or_default()),
            ),
        ];
        headers.push(("tokenSign".into(), token_sign(&sign_fields)));

        // headerSign：把上面所有头组成 JSON 后整体加密
        let header_json = headers_to_json(&headers);
        let env = seal(&header_json)?;
        headers.push(("headerSign".into(), env.wire));

        Ok((headers, env.session))
    }

    /// 本条请求会带出去的设备头（脱敏前的真值），顺序即 [`build_headers`] 里的
    /// 设备段。
    ///
    /// 单独抽出来是给日志用的：`[device]` 摘要必须描述**线上实际发的那一份**，
    /// 包括 `hw_id()` 把硬件标识清成空串这层，否则日志会和报文对不上。
    ///
    /// [`build_headers`]: Client::build_headers
    fn device_pairs(&self) -> Vec<(String, String)> {
        vec![
            ("appVersion".into(), self.device.app_version.clone()),
            ("physicPixel".into(), self.device.physic_pixel.clone()),
            ("logicPixel".into(), self.device.logic_pixel.clone()),
            ("isRoot".into(), self.device.is_root.clone()),
            ("osType".into(), self.device.os_type.clone()),
            ("cpuModel".into(), self.device.cpu_model.clone()),
            ("deviceName".into(), self.device.device_name.clone()),
            ("DeviceId".into(), self.device.device_id.clone()),
            ("osVersion".into(), self.device.os_version.clone()),
            ("User-Agent".into(), self.device.user_agent.clone()),
            ("androidId".into(), hw_id(&self.device.android_id)),
            ("blMac".into(), hw_id(&self.device.bl_mac)),
            ("wifiMac".into(), hw_id(&self.device.wifi_mac)),
            ("IMEI".into(), hw_id(&self.device.imei)),
            (
                "appInstallTime".into(),
                self.device.app_install_time.to_string(),
            ),
            (
                "appUpdateTime".into(),
                self.device.app_update_time.to_string(),
            ),
            (
                "CustomDeviceId".into(),
                hw_id(&self.device.custom_device_id),
            ),
        ]
    }

    /// `[device]` 日志行：设备指纹的脱敏摘要，见 [`crate::api::device_log`]。
    ///
    /// 不含任何凭据，所以可以按需打进提交/规划日志。
    #[must_use]
    pub fn device_log_line(&self) -> String {
        crate::api::device_log::summary(&self.device_pairs())
    }

    /// 带阶段标的 `[device]` 行（`规划` / `提交`），其余同
    /// [`device_log_line`](Client::device_log_line)。
    #[must_use]
    pub fn device_log_line_tagged(&self, tag: &str) -> String {
        crate::api::device_log::summary_tagged(tag, &self.device_pairs())
    }

    /// 本次完整请求头集合，按同一套白名单脱敏。
    ///
    /// 走真实的 [`build_headers`](Client::build_headers)，所以 `headerSign`
    /// 这类由会话密钥生成的信封也在里面（值打 `<redacted>`）。仅供
    /// `pace-forge device headers` 打印，**不进提交流程**。
    ///
    /// # Errors
    ///
    /// 信封加密失败时返回 [`Error`]（系统时间异常等）。
    pub fn dump_headers(&self) -> Result<Vec<(String, String)>, Error> {
        let (headers, _session) = self.build_headers()?;
        Ok(crate::api::device_log::sanitized_all(&headers))
    }

    /// 设备身份指纹：`DeviceId` 的 sha256 前 8 位，用来对比两次运行是不是
    /// 同一套设备身份。原值不出现在日志里。
    #[must_use]
    pub fn device_identity_fingerprint(&self) -> String {
        crate::api::device_log::identity_fingerprint(&self.device.device_id)
    }

    /// 发请求并解密响应。
    ///
    /// 返回业务 JSON 字符串（已解密）。HTTP 非 2xx 也会尝试解密，
    /// 因为服务端有时在错误响应里同样使用加密信封。
    ///
    /// # Errors
    ///
    /// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
    /// 与本机 IO，调用方按类别决定提示与是否重试。
    pub fn request(&self, method: &str, url: &str, body: Option<&Value>) -> Result<String, Error> {
        self.request_with_headers(method, url, body, &[])
    }

    /// 带额外请求头的版本。登录需要 `Authorization: Basic ...`，
    /// 这类头不参与 `headerSign` 的计算（服务端只对设备头做信封）。
    ///
    /// 错误在此处一次性分类（#62）：厂商业务码走
    /// [`ErrorKind::classify_vendor`]，传输层失败归 `Network`，本地构造失败
    /// 归 `Client`，响应体损坏归 `Protocol`/`Json`。
    ///
    /// # Errors
    ///
    /// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
    /// 与本机 IO，调用方按类别决定提示与是否重试。
    pub fn request_with_headers(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
        extra_headers: &[(&str, &str)],
    ) -> Result<String, Error> {
        let (headers, session) = self.build_headers()?;

        let mut req = match method.to_uppercase().as_str() {
            "GET" => self.agent.get(url),
            "POST" => self.agent.post(url),
            "PUT" => self.agent.put(url),
            m => return Err(ErrorKind::Client(format!("不支持的 method: {m}"))),
        };
        for (k, v) in &headers {
            req = req.set(k, v);
        }
        for (k, v) in extra_headers {
            req = req.set(k, v);
        }

        // POST body 同样要打信封（`encryptBody`）。响应仍用 headerSign 的会话密钥解密，
        // 所以 body 信封派生出的 key 直接丢弃——服务端不用它加密响应。
        let resp = match body {
            Some(b) => {
                let plain = serde_json::to_string(b).map_err(ErrorKind::Json)?;
                let body_env = seal(&plain)?;
                req.send_string(&body_env.wire)
            }
            None => req.call(),
        };

        let (status, text) = match resp {
            Ok(r) => (
                r.status(),
                r.into_string()
                    .map_err(|e| ErrorKind::Network(e.to_string()))?,
            ),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap_or_default()),
            Err(e) => return Err(ErrorKind::Network(e.to_string())),
        };

        if text.trim().is_empty() {
            return Err(ErrorKind::Protocol {
                code: None,
                msg: format!("HTTP {status} 响应为空"),
            });
        }
        // 服务端集群故障的**第一道拦截**。
        //
        // `expect_ok` 里已经认 `error=-10000` 并给出「跟你无关」的说明，但那
        // 条路要求响应能正常解密成业务 JSON。实际故障时后端把注册中心的异常
        // 原样透传，可能是 HTTP 5xx、可能没有加密信封、也可能信封结构不完整
        // 导致解密失败——三种都会在走到 `expect_ok` 之前就返回，用户看到的就
        // 只剩「解密失败」「HTTP 500」，然后又去换网络重装（issue #3 那位
        // 折腾了两天说的就是这个）。所以在这里按原始文本先认一次。
        if let Some(msg) = server_fault_hint(&text, status) {
            return Err(ErrorKind::Protocol {
                code: Some(crate::crypto::CODE_SERVER_FAULT),
                msg,
            });
        }
        // 网关级错误（如 Spring 的 404 页）是明文且无加密信封，直接透出原文
        if text.contains("\"status\":404") || text.contains("No message available") {
            return Err(ErrorKind::Protocol {
                code: None,
                msg: format!("HTTP {status} 网关错误: {}", truncate(&text, 200)),
            });
        }

        // 有些接口 decryptResponse=false，直接返回业务 JSON。探测：无 r 字段即明文。
        let looks_encrypted = text.contains("\"r\"") && text.contains("\"v\"");
        if !looks_encrypted {
            return Ok(text);
        }

        match decrypt::open(&text, &session, self.require_signature) {
            Ok(d) => Ok(d.body),
            Err(e) => Err(ErrorKind::Protocol {
                code: None,
                msg: format!(
                    "HTTP {status} 解密失败: {e}；原文 {} ",
                    truncate(&text, 120)
                ),
            }),
        }
    }
}

fn headers_to_json(headers: &[(String, String)]) -> String {
    let mut map = serde_json::Map::new();
    for (k, v) in headers {
        map.insert(k.clone(), Value::String(v.clone()));
    }
    Value::Object(map).to_string()
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// 原始响应文本里能认出的「服务端集群故障」吗？
///
/// 认两种特征：`error=-10000` 和注册中心那句 `Forbid consumer ... from
/// registry`。后者是前者的通常伴随物，单独出现（比如被包在纯文本里）也算。
/// 认出来就返回统一的说明，认不出返回 `None` 让调用方继续走原有逻辑。
#[must_use]
pub fn server_fault_hint(text: &str, status: u16) -> Option<String> {
    let code_hit = has_server_fault_code(text);
    let reg_hit = text.contains("Forbid consumer") || text.contains("registry access list");
    if !code_hit && !reg_hit {
        return None;
    }
    Some(format!(
        "服务端集群故障（error=-10000，HTTP {status}），跟你这边无关，别折腾本地环境：\n\
         {}\n\n\
         这条错误是对方后端内部服务调用被注册中心白名单拦下后原样透传的，\n\
         登录、查记录、拉策略会一起失败。换网络、换账号、重装、重新编译都没有\n\
         用——等后端恢复即可。",
        truncate(text, 200)
    ))
}

/// 报文里是否真的带 `error=-10000` 这个错误码（精确匹配，不做子串匹配）。
///
/// JSON 能解析就看顶层 `error` 字段；包在纯文本里时按「数字/- 连续串」切词，
/// 只认整段恰好等于 `-10000`，避免 `-100001`、时间戳之类误报。
fn has_server_fault_code(text: &str) -> bool {
    if let Ok(v) = serde_json::from_str::<Value>(text.trim())
        && v.get("error").and_then(Value::as_i64) == Some(-10000)
    {
        return true;
    }
    text.split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .any(|tok| tok == "-10000")
}

/// 便捷方法：解析业务 JSON 并检查 `error` 字段。
///
/// 厂商业务码在此分类（#62）：`-10000` 集群故障保留长说明并归 `Protocol`，
/// 其余走 [`ErrorKind::classify_vendor`]。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn expect_ok(body: &str) -> Result<Value, Error> {
    let v: Value = serde_json::from_str(body)?;
    let code = v.get("error").and_then(serde_json::Value::as_i64);
    if code == Some(crate::crypto::CODE_OK) {
        return Ok(v);
    }
    let msg = v
        .get("message")
        .and_then(|x| x.as_str())
        .unwrap_or("未知错误");
    // 服务端内部故障要单独说清楚。它长得像「业务错误」，其实是后端服务被
    // 注册中心白名单拒绝后把异常原样透传上来，跟本地环境一点关系都没有。
    // 不点明的话，用户会去换网络、重装、换账号、挂代理，全白费
    // （issue #3 里那位折腾了整整两天）。
    if code == Some(crate::crypto::CODE_SERVER_FAULT) {
        return Err(ErrorKind::Protocol {
            code: Some(crate::crypto::CODE_SERVER_FAULT),
            msg: format!(
                "服务端集群故障（error=-10000），跟你这边无关，别折腾本地环境：{msg}\n\n\
                 这条错误是对方后端内部服务调用被拦（日志里通常带 \n\
                 `Forbid consumer x.x.x.x access service ... from registry ...:2181`），\n\
                 登录、查记录、拉策略会一起失败。\n\
                 换网络、换账号、重装、重新编译都没有用——等后端恢复即可。"
            ),
        });
    }
    // 有的接口把 -10000 包在别的字段里（`r` / `data` / 纯文本 message），
    // 走到这儿 code 认不出来，但原始文本认得出来，别再给「业务错误」了。
    if let Some(hint) = server_fault_hint(msg, 200) {
        return Err(ErrorKind::Protocol {
            code: Some(crate::crypto::CODE_SERVER_FAULT),
            msg: hint,
        });
    }
    // 会话被服务端否掉：有些接口只回一句中文、**不带业务码**
    // （issue #138 实测 `message=token有误或缓存中token不存在`）。落到
    // `Protocol` 会有三个后果：控制台按 502 显示「业务错误」、调度器当成
    // 可重试的上游故障、账号列表照旧显示「已登录」。这里认出凭据类文案，
    // 归 `Auth`——状态码 401、调度器判「需要重登」、账号标成需重登。
    if session_rejected(msg) {
        return Err(ErrorKind::Auth(format!(
            "服务端不认这套凭据（{msg}）：会话已失效，去账号管理重新登录该账号"
        )));
    }
    Err(match code {
        Some(c) => ErrorKind::classify_vendor(c, msg),
        None => ErrorKind::Protocol {
            code: None,
            msg: format!("业务错误 message={msg}"),
        },
    })
}

/// 服务端这句 `message` 是在说「你的 token 我不认」吗？
///
/// 只认**同时**出现 token 与否定词的组合，避免把「设备异常」「不在有效时段」
/// 这类同样无码的业务错误误判成掉登录。实测原文见 issue #138。
#[must_use]
pub fn session_rejected(msg: &str) -> bool {
    let lower = msg.to_lowercase();
    if !lower.contains("token") {
        return false;
    }
    ["有误", "不存在", "失效", "过期", "无效", "为空"]
        .iter()
        .any(|w| msg.contains(w))
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
