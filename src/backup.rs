#![allow(
    clippy::cast_possible_truncation,
    reason = "时间戳截断到 i64 毫秒，值域远小于 2^63"
)]

//! 换机搬家用的加密迁移包（`.pfbackup`）。
//!
//! 解决换电脑 / 重装系统时的两个硬伤：
//!
//! 1. **漏拷设备标识**：设备号存在 `<HOME>/.pace-forge-device-id[-<scope>]`，
//!    新机器上读不到就会现场生成一个新的 ⇒ 服务端判「换了手机」⇒ 直接回
//!    `10121 此账号已在其他设备登录`，账号锁一小时。
//! 2. **账号库解不开**：`accounts.json` 里的密码用本机指纹（machine-id /
//!    主机名 + 用户名）派生的密钥加密，文件拷到新机器上解不出明文。
//!
//! 迁移包的流程就是替你把这两件事办完：导出时把设备号、机型、账号库（密码
//! 解成明文再封进包里）、手绘禁区与出口代理一起打成一个口令加密的文本包；
//! 导入时**先用新机器自己的密钥重新加密密码**，再按「设备号 → 机型 → 账号库
//! → 禁区」的顺序落盘。
//!
//! 加密格式（Encrypt-then-MAC）：
//!
//! - 口令经 100,000 轮 SHA-256（带 16 字节随机盐）派生 16 字节 AES 密钥与
//!   32 字节 HMAC 密钥，两条派生链用不同前缀做域分离；
//! - AES-128-CBC（PKCS#7）+ 16 字节随机 IV 加密 UTF-8 JSON 载荷；
//! - HMAC-SHA256 覆盖 `盐 ‖ IV ‖ 密文`，解密前常量时间验签 ⇒ 错口令与篡改
//!   都在解密前被挡掉，不会解出垃圾再去写盘。
//!
//! 包里是明文密码，口令强度直接决定安全性：包文件和口令分开放（别塞同一个
//! 网盘），导完把包删掉。

use crate::api::accounts::{self, Account, Book, open_password, seal_password};
use crate::api::client;
use crate::api::session::{data_dir_in, home_dir};
use crate::error::{Error, ErrorKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

/// 迁移包的文件前缀。版本写在前缀里，未来改格式可以并存。
pub const BACKUP_PREFIX: &str = "pace-forge-backup-v1:";

/// KDF 迭代轮数。100,000 轮在普通机器上是几十毫秒量级，够挡住离线爆破的
/// 暴力尝试，又不至于让 CLI 卡住。
const KDF_ROUNDS: u32 = 100_000;

/// 口令最小长度。包里是明文密码，再短就等于没加密。
const MIN_PASSPHRASE_CHARS: usize = 6;

/// 当前载荷格式版本。
const FORMAT_VERSION: u32 = 2;

/// 包里的账号（密码是**明文**，只在内存与密文出现过）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupAccount {
    id: String,
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    uid: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    unid: String,
    #[serde(default)]
    remark: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    school: String,
    #[serde(default)]
    last_login_ms: i64,
    #[serde(default)]
    last_submit_ms: i64,
    #[serde(default = "default_true")]
    enabled: bool,
}

/// 包里带 `enabled` 缺省为真：老包没有这个字段时按启用处理。
fn default_true() -> bool {
    true
}

/// 迁移包载荷。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupPayload {
    format_version: u32,
    exported_at_ms: i64,
    accounts: Vec<BackupAccount>,
    /// 作用域（手机号；空串代表默认设备）→ 32 位十六进制设备号。
    #[serde(default)]
    device_ids: BTreeMap<String, String>,
    /// 作用域 → 机型代号。
    #[serde(default)]
    device_models: BTreeMap<String, String>,
    /// 本地手绘禁区（建筑/水面轮廓）。
    #[serde(default)]
    blockers: Vec<Vec<(f64, f64)>>,
    /// 出口代理，只留 `http://host:port`，不带凭据。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    egress_proxy: String,
    /// 常用路线预设（与网页/命令行共用同一份 presets.json）。
    #[serde(default)]
    presets: Vec<crate::presets::RoutePreset>,
}

/// 导入结果，给 CLI 打印用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// 恢复的设备号个数。
    pub device_ids: usize,
    /// 恢复的机型个数。
    pub device_models: usize,
    /// 写入或更新的账号个数。
    pub accounts: usize,
    /// 恢复的禁区块数。
    pub blockers: usize,
    /// 恢复的路线预设条数。
    pub presets: usize,
    /// 导入前快照目录（可回滚到导入前状态）。
    pub snapshot: Option<String>,
}

// ---------------------------------------------------------------------------
// 加密
// ---------------------------------------------------------------------------

/// 标准 HMAC-SHA256（RFC 2104）。只为这一个用途，不引 `hmac` 依赖。
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let mut h = Sha256::new();
        h.update(key);
        k[..32].copy_from_slice(&h.finalize());
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner);
    let out = outer.finalize();
    let mut tag = [0u8; 32];
    tag.copy_from_slice(&out);
    tag
}

/// 常量时间比较：验签失败也要走完整轮，别让计时差泄露前缀信息。
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 迭代 SHA-256 派生 `(enc_key[16], mac_key[32])`。
///
/// 两条链用不同的域前缀起步，否则同一份中间状态会同时当两把钥匙用。
fn derive_keys(passphrase: &str, salt: &[u8; 16]) -> ([u8; 16], [u8; 32]) {
    let iterated = |domain: &[u8]| -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(domain);
        h.update(salt);
        h.update(passphrase.as_bytes());
        let mut digest = h.finalize();
        for _ in 0..KDF_ROUNDS {
            let mut h = Sha256::new();
            h.update(digest);
            h.update(salt);
            digest = h.finalize();
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&digest);
        out
    };
    let enc = iterated(b"pace-forge-backup/enc");
    let mac = iterated(b"pace-forge-backup/mac");
    let mut enc_key = [0u8; 16];
    enc_key.copy_from_slice(&enc[..16]);
    (enc_key, mac)
}

/// 把载荷封成一个可复制粘贴的文本包。
fn seal(payload: &BackupPayload, passphrase: &str) -> Result<String, Error> {
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use base64::Engine;
    use rand::RngExt;
    type Enc = cbc::Encryptor<aes::Aes128>;

    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(ErrorKind::client(format!(
            "口令至少 {MIN_PASSPHRASE_CHARS} 个字符：包里有明文密码"
        )));
    }
    let mut rng = rand::rng();
    let mut salt = [0u8; 16];
    let mut iv = [0u8; 16];
    rng.fill(&mut salt);
    rng.fill(&mut iv);

    let json = serde_json::to_vec(payload)?;
    let (enc_key, mac_key) = derive_keys(passphrase, &salt);
    let ct = Enc::new(&enc_key.into(), &iv.into()).encrypt_padded_vec::<Pkcs7>(&json);

    let mut mac_input = Vec::with_capacity(32 + ct.len());
    mac_input.extend_from_slice(&salt);
    mac_input.extend_from_slice(&iv);
    mac_input.extend_from_slice(&ct);
    let tag = hmac_sha256(&mac_key, &mac_input);

    let mut blob = mac_input;
    blob.extend_from_slice(&tag);
    Ok(format!(
        "{BACKUP_PREFIX}{}",
        base64::engine::general_purpose::STANDARD.encode(blob)
    ))
}

/// 校验并解开文本包。错口令、被改过一个字节、截断都在这里挡住。
fn open(content: &str, passphrase: &str) -> Result<BackupPayload, Error> {
    use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    use base64::Engine;
    type Dec = cbc::Decryptor<aes::Aes128>;

    let text = content.trim();
    let Some(b64) = text.strip_prefix(BACKUP_PREFIX) else {
        return Err(ErrorKind::client(format!(
            "不是 pace-forge 迁移包：缺少 {BACKUP_PREFIX} 前缀"
        )));
    };
    let blob = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| ErrorKind::client(format!("迁移包不是合法 base64：{e}")))?;
    if blob.len() < 16 + 16 + 32 {
        return Err(ErrorKind::client("迁移包被截断".into()));
    }
    let (salt, rest) = blob.split_at(16);
    let (iv, rest) = rest.split_at(16);
    let (ct, tag) = rest.split_at(rest.len() - 32);

    let mut salt_arr = [0u8; 16];
    salt_arr.copy_from_slice(salt);
    let (enc_key, mac_key) = derive_keys(passphrase, &salt_arr);

    let mut mac_input = Vec::with_capacity(blob.len() - 32);
    mac_input.extend_from_slice(salt);
    mac_input.extend_from_slice(iv);
    mac_input.extend_from_slice(ct);
    let want = hmac_sha256(&mac_key, &mac_input);
    if !ct_eq(&want, tag) {
        return Err(ErrorKind::client(
            "口令不对或迁移包被改动过（HMAC 校验失败）".into(),
        ));
    }

    let mut iv_arr = [0u8; 16];
    iv_arr.copy_from_slice(iv);
    let json = Dec::new(&enc_key.into(), &iv_arr.into())
        .decrypt_padded_vec::<Pkcs7>(ct)
        .map_err(|_| ErrorKind::client("解密失败：密文长度或填充不合法".into()))?;
    let payload: BackupPayload = serde_json::from_slice(&json)
        .map_err(|e| ErrorKind::client(format!("迁移包内的 JSON 解析失败：{e}")))?;
    if payload.format_version > FORMAT_VERSION {
        return Err(ErrorKind::client(format!(
            "迁移包格式版本 {} 高于本程序支持的 {FORMAT_VERSION}，请升级",
            payload.format_version
        )));
    }
    Ok(payload)
}

// ---------------------------------------------------------------------------
// 收集与落盘
// ---------------------------------------------------------------------------

/// 导出：`base` 是 HOME 基目录，`dir` 是数据目录（默认 `<base>/.pace-forge`）。
fn collect(base: &Path, dir: &Path) -> BackupPayload {
    let book = accounts::load_in_dir(dir);
    let mut accounts_out = Vec::with_capacity(book.accounts.len());
    for acc in &book.accounts {
        // 换过机器 / 改过主机名时旧密文解不开：此时密码留空，导入后需要重登，
        // 但不能因此让整份迁移失败（设备号与账号信息照样有用）。
        let password = if acc.password_enc.is_empty() {
            String::new()
        } else {
            open_password(&acc.password_enc).unwrap_or_default()
        };
        accounts_out.push(BackupAccount {
            id: acc.id.clone(),
            username: acc.username.clone(),
            password,
            uid: acc.uid.clone(),
            token: acc.token.clone(),
            unid: acc.unid.clone(),
            remark: acc.remark.clone(),
            name: acc.name.clone(),
            school: acc.school.clone(),
            last_login_ms: acc.last_login_ms,
            last_submit_ms: acc.last_submit_ms,
            enabled: acc.enabled,
        });
    }

    let mut device_ids = BTreeMap::new();
    let mut device_models = BTreeMap::new();
    // 默认设备（旧版本共用那一份）也要带走：只有一个账号的老用户就是它。
    let mut scopes: Vec<String> = vec![String::new()];
    for acc in &book.accounts {
        if !acc.username.is_empty() {
            scopes.push(acc.username.clone());
        }
    }
    scopes.sort();
    scopes.dedup();
    for scope in &scopes {
        let path = client::device_id_path_in(base, scope);
        if let Ok(raw) = std::fs::read_to_string(&path) {
            let id = raw.trim().to_string();
            if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
                device_ids.insert(scope.clone(), id);
            }
        }
        if !scope.is_empty()
            && let Some(model) = client::device_model_in(base, scope)
        {
            device_models.insert(scope.clone(), model);
        }
    }

    let exported_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);

    BackupPayload {
        format_version: if accounts_out.iter().any(|a| !a.remark.is_empty()) {
            FORMAT_VERSION
        } else {
            1
        },
        exported_at_ms,
        accounts: accounts_out,
        device_ids,
        device_models,
        blockers: crate::track::roadnet::load_local_blockers_in(base),
        egress_proxy: sanitize_proxy(&crate::config::global().network.egress_proxy),
        presets: crate::presets::load_in(dir),
    }
}

/// 出口代理只留 `scheme://host[:port]`：`http://user:pass@host:port` 里的
/// 凭据不该跟着迁移包到处跑。
///
/// 不引 `url` crate（它只是 `ureq` 的传递依赖）：这里只要「协议 + 主机端口」，
/// 手写两刀比拉一个新直接依赖划算，也更明确地拒绝畸形值。
fn sanitize_proxy(raw: &str) -> String {
    let t = raw.trim();
    let Some((scheme, rest)) = t.split_once("://") else {
        return String::new();
    };
    // 凭据在最后一个 `@` 之前；路径、查询串一律丢掉。
    let host_port = rest.rsplit('@').next().unwrap_or(rest);
    let host_port = host_port.split('/').next().unwrap_or(host_port).trim();
    if scheme.is_empty() || host_port.is_empty() {
        return String::new();
    }
    format!("{scheme}://{host_port}")
}

/// 导入：先设备号、再机型、再账号库，最后禁区。
///
/// 顺序有讲究：设备号必须最先落盘，后面的重建客户端才会带着**旧设备**去连，
/// 否则导入后又是一个新设备，等于白导。
///
/// 落盘前先把会被改写的文件快照到 `<数据目录>/import-snapshot-<毫秒>/`：
/// 五步里任何一步失败就按快照回滚，避免留下「账号换了一半、禁区还是旧的」
/// 这种半份状态。禁区不再无视 `overwrite` 直接整份替换——`overwrite` 为假时
/// 与本地合并去重，为真时才替换（此时同样有快照兜底）。
fn apply(
    base: &Path,
    dir: &Path,
    payload: &BackupPayload,
    overwrite: bool,
) -> Result<(ImportReport, Book), Error> {
    let snapshot = snapshot_before_import(base, dir, payload)?;
    match apply_steps(base, dir, payload, overwrite) {
        Ok((mut report, book)) => {
            report.snapshot = Some(snapshot.to_string_lossy().into_owned());
            Ok((report, book))
        }
        Err(e) => match restore_snapshot(&snapshot) {
            Ok(()) => Err(ErrorKind::client(format!(
                "{}（已回滚到导入前状态，快照 {}）",
                e.message(),
                snapshot.display()
            ))),
            Err(restore_err) => Err(ErrorKind::client(format!(
                "{}；回滚也失败了（{}），导入前的文件在 {}，请手动恢复",
                e.message(),
                restore_err,
                snapshot.display()
            ))),
        },
    }
}

/// 快照目录名前缀。
const SNAPSHOT_PREFIX: &str = "import-snapshot-";

/// 本次导入可能改写的文件（存在的才进快照）。
fn snapshot_targets(base: &Path, dir: &Path, payload: &BackupPayload) -> Vec<std::path::PathBuf> {
    let mut out = vec![
        dir.join("accounts.json"),
        crate::track::roadnet::blockers_path_in(base),
        crate::presets::presets_path_in(dir),
    ];
    for scope in payload
        .device_ids
        .keys()
        .chain(payload.device_models.keys())
    {
        out.push(client::device_id_path_in(base, scope));
        out.push(client::device_model_path_in(base, scope));
    }
    out.sort();
    out.dedup();
    out
}

/// 把 [`snapshot_targets`] 里存在的文件拷进快照目录，并写一份清单
/// （清单记「快照内文件名 → 原始绝对路径」，回滚照它拷回去；导入前不存在
/// 的路径也记一条 `existed: false`，回滚时删掉——否则新写出来的文件会残留）。
fn snapshot_before_import(
    base: &Path,
    dir: &Path,
    payload: &BackupPayload,
) -> Result<std::path::PathBuf, Error> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let snapshot = dir.join(format!("{SNAPSHOT_PREFIX}{stamp}"));
    std::fs::create_dir_all(&snapshot)
        .map_err(|e| ErrorKind::client(format!("建快照目录失败: {e}")))?;
    let mut manifest = Vec::new();
    for (i, path) in snapshot_targets(base, dir, payload).iter().enumerate() {
        let existed = path.is_file();
        let name = format!("{i:02}");
        if existed {
            std::fs::copy(path, snapshot.join(&name))
                .map_err(|e| ErrorKind::client(format!("快照 {} 失败: {e}", path.display())))?;
        }
        manifest.push(serde_json::json!({
            "file": name,
            "path": path.to_string_lossy(),
            "existed": existed,
        }));
    }
    std::fs::write(
        snapshot.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)
            .map_err(|e| ErrorKind::client(format!("写快照清单失败: {e}")))?,
    )
    .map_err(|e| ErrorKind::client(format!("写快照清单失败: {e}")))?;
    Ok(snapshot)
}

/// 按快照清单把文件拷回原位；导入前不存在的路径删掉。
fn restore_snapshot(snapshot: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(snapshot.join("manifest.json"))
        .map_err(|e| format!("读快照清单失败: {e}"))?;
    let list: Vec<serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| format!("快照清单损坏: {e}"))?;
    for item in list {
        let Some(path) = item.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        let existed = item
            .get("existed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        if !existed {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                // 没写成功就是本来就不存在，正常。
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("删除 {path} 失败: {e}")),
            }
            continue;
        }
        let Some(name) = item.get("file").and_then(|v| v.as_str()) else {
            continue;
        };
        std::fs::copy(snapshot.join(name), path).map_err(|e| format!("恢复 {path} 失败: {e}"))?;
    }
    Ok(())
}

/// Boundary check for imported blocker polygons: finite values inside the
/// legal lat/lng ranges, so a bad package cannot seed out-of-range geometry.
fn validate_blockers(polys: &[Vec<(f64, f64)>]) -> Result<(), Error> {
    for poly in polys {
        for &(lat, lng) in poly {
            if !lat.is_finite()
                || !lng.is_finite()
                || !(-90.0..=90.0).contains(&lat)
                || !(-180.0..=180.0).contains(&lng)
            {
                return Err(ErrorKind::client("迁移包内禁区坐标越界".into()));
            }
        }
    }
    Ok(())
}

/// Boundary checks for imported accounts: ids and phone numbers must be
/// present and sane, credential fields must not be absurdly long. A bad
/// package must not seed the local book with unusable or hostile rows.
fn validate_accounts(accounts: &[BackupAccount]) -> Result<(), Error> {
    for a in accounts {
        if a.id.trim().is_empty() || a.id.len() > 128 {
            return Err(ErrorKind::client("迁移包内账号 id 为空或超长".into()));
        }
        if a.username.trim().is_empty() || a.username.len() > 32 {
            return Err(ErrorKind::client(format!(
                "迁移包内账号 {} 的手机号为空或超长",
                a.id
            )));
        }
        if a.uid.len() > 64 || a.token.len() > 512 || a.unid.len() > 512 {
            return Err(ErrorKind::client(format!(
                "迁移包内账号 {} 的登录态字段超长",
                a.id
            )));
        }
        if a.remark.chars().count() > 40 || a.remark.chars().any(char::is_control) {
            return Err(ErrorKind::client("迁移包内账号备注无效".into()));
        }
        if a.name.len() > 128 || a.school.len() > 128 {
            return Err(ErrorKind::client(format!(
                "迁移包内账号 {} 的名称/学校超长",
                a.id
            )));
        }
    }
    Ok(())
}

/// [`apply`] 的实际落盘步骤：任一步失败由调用方按快照回滚。
fn apply_steps(
    base: &Path,
    dir: &Path,
    payload: &BackupPayload,
    overwrite: bool,
) -> Result<(ImportReport, Book), Error> {
    let mut report = ImportReport::default();
    validate_blockers(&payload.blockers)?;
    validate_accounts(&payload.accounts)?;

    for (scope, id) in &payload.device_ids {
        client::write_device_id_in(base, scope, id)?;
        report.device_ids += 1;
    }
    for (scope, model) in &payload.device_models {
        client::save_account_model_in(base, scope, Some(model))?;
        report.device_models += 1;
    }

    let mut book = if overwrite {
        Book::default()
    } else {
        accounts::load_in_dir(dir)
    };
    for ba in &payload.accounts {
        let password_enc = if ba.password.is_empty() {
            String::new()
        } else {
            seal_password(&ba.password)?
        };
        let remark = if payload.format_version == 1 && ba.remark.is_empty() {
            book.get(&ba.id)
                .map(|a| a.remark.clone())
                .unwrap_or_default()
        } else {
            ba.remark.clone()
        };
        book.upsert(Account {
            id: ba.id.clone(),
            username: ba.username.clone(),
            password_enc,
            uid: ba.uid.clone(),
            token: ba.token.clone(),
            unid: ba.unid.clone(),
            remark,
            name: ba.name.clone(),
            school: ba.school.clone(),
            last_login_ms: ba.last_login_ms,
            last_submit_ms: ba.last_submit_ms,
            enabled: ba.enabled,
            // 备份里不带「被服务端否掉」的标记：那是当时那台机器上的会话状态，
            // 导入后应当作待验证，第一次请求失败会重新标上（issue #138）。
            ..Default::default()
        });
        report.accounts += 1;
    }
    accounts::save_in_dir(dir, &book)?;

    if overwrite {
        // 覆盖模式：以包内禁区为准，空包就清空（快照可回滚）。
        crate::track::roadnet::save_local_blockers_in(base, &payload.blockers)?;
        report.blockers = payload.blockers.len();
    } else if !payload.blockers.is_empty() {
        // 合并模式：同形状去重后追加，绝不丢本地手绘的那几块。
        let mut polys = crate::track::roadnet::load_local_blockers_in(base);
        for p in &payload.blockers {
            if !polys.iter().any(|q| q == p) {
                polys.push(p.clone());
            }
        }
        crate::track::roadnet::save_local_blockers_in(base, &polys)?;
        report.blockers = payload.blockers.len();
    }
    if !payload.presets.is_empty() {
        // 按 ID 合并：同 ID 覆盖，新 ID 追加；`--overwrite` 时整份替换。
        // Imported presets go through the same validation as web/CLI saves:
        // name, distance, pace, mode, drawn-point count and coordinate bounds
        // are rejected before anything lands on disk.
        let mut list = if overwrite {
            Vec::new()
        } else {
            crate::presets::load_in(dir)
        };
        for p in &payload.presets {
            let mut p = p.clone();
            crate::presets::validate(&mut p)?;
            if let Some(slot) = list.iter_mut().find(|x| x.id == p.id) {
                *slot = p;
            } else if list.len() < crate::presets::MAX_PRESETS {
                list.push(p);
            }
        }
        crate::presets::save_in(dir, &list)?;
        report.presets = payload.presets.len();
    }
    Ok((report, book))
}

/// 导出前的内容清单：给网页「导出」按钮显示「这次会带走什么」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    /// 账号数。
    pub accounts: usize,
    /// 设备号个数。
    pub device_ids: usize,
    /// 机型个数。
    pub device_models: usize,
    /// 手绘禁区块数。
    pub blockers: usize,
    /// 路线预设条数。
    pub presets: usize,
    /// 是否配了出口代理（凭据不带走）。
    pub has_proxy: bool,
    /// 生成文件名用的时间戳（毫秒）。
    pub exported_at_ms: i64,
}

/// 读一遍本机状态，汇总迁移包会带走的内容（不加密、不写盘）。
#[must_use]
pub fn summary() -> ExportSummary {
    let p = collect(&home_dir(), &accounts_data_dir());
    ExportSummary {
        accounts: p.accounts.len(),
        device_ids: p.device_ids.len(),
        device_models: p.device_models.len(),
        blockers: p.blockers.len(),
        presets: p.presets.len(),
        has_proxy: !p.egress_proxy.is_empty(),
        exported_at_ms: p.exported_at_ms,
    }
}

/// 导出迁移包（生产路径）。
///
/// # Errors
///
/// 口令短于 6 位、载荷序列化失败或加密失败时返回 [`Error`]。
pub fn export(passphrase: &str) -> Result<String, Error> {
    let base = home_dir();
    let dir = accounts_data_dir();
    seal(&collect(&base, &dir), passphrase)
}

/// 导入迁移包（生产路径）。
///
/// # Errors
///
/// 前缀/编码不对、口令不对、HMAC 校验失败、包内 JSON 不合法、或落盘失败时
/// 返回 [`Error`]；调用方应当先验证再写盘，失败时不要留下半份状态。
pub fn import(content: &str, passphrase: &str, overwrite: bool) -> Result<ImportReport, Error> {
    import_with_book(content, passphrase, overwrite).map(|(report, _)| report)
}

/// 返回同一笔成功导入的账号簿，供控制台在解锁前接管。
pub(crate) fn import_with_book(
    content: &str,
    passphrase: &str,
    overwrite: bool,
) -> Result<(ImportReport, Book), Error> {
    let payload = open(content, passphrase)?;
    let base = home_dir();
    let dir = accounts_data_dir();
    apply(&base, &dir, &payload, overwrite)
}

/// 账号库所在目录：设了 `PACE_FORGE_DATA_DIR` 就跟着走，否则 `<HOME>/.pace-forge`。
fn accounts_data_dir() -> std::path::PathBuf {
    crate::api::session::data_dir_override().unwrap_or_else(|| data_dir_in(&home_dir()))
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
