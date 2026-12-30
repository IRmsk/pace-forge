use super::*;
use crate::test_support::TestDir;

fn payload() -> BackupPayload {
    let mut device_ids = BTreeMap::new();
    device_ids.insert(
        String::new(),
        "0123456789abcdef0123456789abcdef".to_string(),
    );
    device_ids.insert(
        "13800000000".to_string(),
        "fedcba9876543210fedcba9876543210".to_string(),
    );
    let mut device_models = BTreeMap::new();
    device_models.insert("13800000000".to_string(), "PHK110".to_string());
    BackupPayload {
        format_version: FORMAT_VERSION,
        exported_at_ms: 1_766_000_000_000,
        accounts: vec![BackupAccount {
            id: "acc-1".into(),
            username: "13800000000".into(),
            password: "secret-pass".into(),
            uid: "u1".into(),
            token: "t1".into(),
            unid: "n1".into(),
            remark: "测试备注".into(),
            name: "小明".into(),
            school: "某大学".into(),
            last_login_ms: 1,
            last_submit_ms: 2,
            enabled: true,
        }],
        device_ids,
        device_models,
        blockers: vec![vec![
            (47.38, 103.95),
            (47.3801, 103.95),
            (47.3801, 103.9501),
        ]],
        egress_proxy: "http://127.0.0.1:7890".into(),
        presets: vec![
            serde_json::from_value(serde_json::json!({
                "id": "p1", "name": "东区操场 2km", "mode": "stadium", "lane": 3,
                "distance": 2.0, "paceMin": 5.5, "paceMax": 6.6,
            }))
            .expect("样例预设"),
        ],
    }
}

/// 封包 → 解包：字段一个不少，密码还是明文（导入时才重新加密）。
#[test]
fn seal_and_open_roundtrip() {
    let p = payload();
    let text = seal(&p, "correct horse").unwrap();
    assert!(text.starts_with(BACKUP_PREFIX));
    let back = open(&text, "correct horse").unwrap();
    assert_eq!(back.accounts.len(), 1);
    assert_eq!(back.accounts[0].password, "secret-pass");
    assert_eq!(back.device_ids.len(), 2);
    assert_eq!(back.blockers.len(), 1);
    assert_eq!(back.egress_proxy, "http://127.0.0.1:7890");
}

/// 错口令与篡改都必须在校验阶段被拒，不能解出半截数据。
#[test]
fn wrong_passphrase_and_tamper_are_rejected() {
    let text = seal(&payload(), "correct horse").unwrap();
    assert!(open(&text, "wrong horse").is_err());

    let mut body = text.trim_start_matches(BACKUP_PREFIX).to_string();
    // 翻转 base64 中间一个字符，密文与 HMAC 同时变，验签必须失败。
    let mid = body.len() / 2;
    let ch = body.as_bytes()[mid];
    let flipped = if ch == b'A' { "B" } else { "A" };
    body.replace_range(mid..=mid, flipped);
    let tampered = format!("{BACKUP_PREFIX}{body}");
    assert!(open(&tampered, "correct horse").is_err());
}

/// 短口令直接拒绝封包：包里是明文密码，六个字符是底线。
#[test]
fn short_passphrase_is_rejected() {
    assert!(seal(&payload(), "12345").is_err());
    assert!(seal(&payload(), "123456").is_ok());
}

/// 缺前缀 / 截断的输入要说清是什么问题，而不是崩或解出垃圾。
#[test]
fn malformed_input_errors_are_explicit() {
    let e = open("hello", "correct horse").unwrap_err();
    assert!(e.to_string().contains("前缀"), "{e}");
    let e = open(&format!("{BACKUP_PREFIX}AAAA"), "correct horse").unwrap_err();
    assert!(e.to_string().contains("截断"), "{e}");
}

/// 导出 → 导入：设备号、机型、账号（密码用新机器密钥重封）与禁区都到位。
#[test]
fn export_then_import_restores_device_id_and_accounts() {
    let src = TestDir::new("backup-src");
    let dst = TestDir::new("backup-dst");

    // 源机器：一个账号 + 一个设备号 + 一个机型
    let mut book = Book::default();
    book.upsert(Account {
        id: "acc-1".into(),
        username: "13800000000".into(),
        password_enc: seal_password("secret-pass").unwrap(),
        remark: "晚跑".into(),
        ..Default::default()
    });
    accounts::save_in(src.home(), &book).unwrap();
    client::write_device_id_in(
        src.home(),
        "13800000000",
        "0123456789abcdef0123456789abcdef",
    )
    .unwrap();
    client::save_account_model_in(src.home(), "13800000000", Some("PHK110")).unwrap();

    let dir_src = crate::api::session::data_dir_in(src.home());
    let text = seal(&collect(src.home(), &dir_src), "correct horse").unwrap();

    // 目标机器：换台机器导进去
    let payload = open(&text, "correct horse").unwrap();
    assert_eq!(payload.format_version, 2);
    let dir_dst = crate::api::session::data_dir_in(dst.home());
    let (report, _) = apply(dst.home(), &dir_dst, &payload, false).unwrap();
    assert_eq!(report.accounts, 1);
    assert_eq!(report.device_ids, 1);

    let restored = accounts::load_in(dst.home());
    let acc = restored.by_username("13800000000").unwrap();
    assert_eq!(acc.label(), "晚跑");
    assert_eq!(open_password(&acc.password_enc).unwrap(), "secret-pass");

    let id_path = client::device_id_path_in(dst.home(), "13800000000");
    let id = std::fs::read_to_string(&id_path).unwrap();
    assert_eq!(id.trim(), "0123456789abcdef0123456789abcdef");
    assert_eq!(
        client::device_model_in(dst.home(), "13800000000").as_deref(),
        Some("PHK110")
    );
}

#[test]
fn legacy_merge_preserves_existing_remark() {
    let temp = TestDir::new("old-backup-remark");
    let mut book = Book::default();
    book.upsert(Account {
        id: "a".into(),
        username: "user-a".into(),
        remark: "晚跑".into(),
        ..Default::default()
    });
    accounts::save_in(temp.home(), &book).unwrap();
    let mut payload = collect(temp.home(), &temp.data());
    payload.format_version = 1;
    payload.accounts[0].remark.clear();
    let (_, merged) = apply(temp.home(), &temp.data(), &payload, false).unwrap();
    assert_eq!(merged.accounts[0].remark, "晚跑");
    assert_eq!(accounts::load_in(temp.home()).accounts[0].remark, "晚跑");
}

/// 合并模式不碰本地手绘禁区，导入的那几块追加在后面。
#[test]
fn import_merges_blockers_without_overwrite() {
    let dir = TestDir::new("backup-merge");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);
    let local: Vec<Vec<(f64, f64)>> = vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]];
    crate::track::roadnet::save_local_blockers_in(home, &local).unwrap();

    let mut payload = payload();
    payload.device_ids.clear();
    payload.device_models.clear();
    payload.accounts.clear();
    payload.presets.clear();
    payload.blockers = vec![vec![(5.0, 5.0), (6.0, 5.0), (6.0, 6.0)]];

    let (report, _) = apply(home, &data, &payload, false).unwrap();
    assert_eq!(report.blockers, 1);
    assert!(report.snapshot.is_some(), "导入必须留快照");
    let merged = crate::track::roadnet::load_local_blockers_in(home);
    assert_eq!(merged.len(), 2, "本地禁区不能被顶掉: {merged:?}");
    assert!(merged.contains(&local[0]));
    assert!(merged.contains(&payload.blockers[0]));
}

/// 覆盖模式以包内为准；包内为空就清空（快照留着能回滚）。
#[test]
fn import_overwrite_replaces_blockers() {
    let dir = TestDir::new("backup-overwrite");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);
    let local: Vec<Vec<(f64, f64)>> = vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]];
    crate::track::roadnet::save_local_blockers_in(home, &local).unwrap();

    let mut payload = payload();
    payload.device_ids.clear();
    payload.device_models.clear();
    payload.accounts.clear();
    payload.presets.clear();
    payload.blockers = vec![vec![(9.0, 9.0), (10.0, 9.0), (10.0, 10.0)]];

    apply(home, &data, &payload, true).unwrap();
    let after = crate::track::roadnet::load_local_blockers_in(home);
    assert_eq!(after, payload.blockers);

    // 包内为空 → 清空
    payload.blockers.clear();
    apply(home, &data, &payload, true).unwrap();
    assert_eq!(
        crate::track::roadnet::load_local_blockers_in(home),
        Vec::<Vec<(f64, f64)>>::new()
    );
}

/// An imported preset beyond the save-time bounds must be rejected: the
/// old code wrote it straight into presets.json, to be noticed only on the
/// next edit.
#[test]
fn import_rejects_preset_out_of_range() {
    let dir = TestDir::new("backup-preset-guard");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);

    let mut payload = payload();
    payload.device_ids.clear();
    payload.device_models.clear();
    payload.accounts.clear();
    payload.blockers.clear();
    payload.presets = vec![
        serde_json::from_value(serde_json::json!({
            "id": "p-bad", "name": "东区操场 2km", "mode": "stadium", "lane": 3,
            "distance": 100.0, "paceMin": 5.5, "paceMax": 6.6,
        }))
        .expect("样例预设"),
    ];

    let err = apply(home, &data, &payload, false).unwrap_err();
    assert!(err.message().contains("里程"), "{}", err.message());
    // Validation failure rolls back: the local preset file stays untouched.
    assert_eq!(crate::presets::load_in(&data), Vec::new());
}

/// Out-of-range blocker coordinates (lat 91, non-finite) must not land;
/// the bad package is rejected before any local write.
#[test]
fn import_rejects_blocker_out_of_range() {
    let dir = TestDir::new("backup-blocker-guard");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);

    let mut payload = payload();
    payload.device_ids.clear();
    payload.device_models.clear();
    payload.accounts.clear();
    payload.presets.clear();
    payload.blockers = vec![vec![(91.0, 103.9), (91.0, 103.91), (91.01, 103.9)]];

    assert!(apply(home, &data, &payload, false).is_err());
    assert!(
        crate::track::roadnet::load_local_blockers_in(home).is_empty(),
        "越界禁区不能写进本地"
    );
}

/// Imported accounts must pass field boundaries before anything lands:
/// the old code upserted whatever the package carried, so an empty id or
/// an absurdly long token would poison the local book.
#[test]
fn import_rejects_account_with_bad_fields() {
    let dir = TestDir::new("backup-account-guard");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);

    let mut empty_id = payload();
    empty_id.device_ids.clear();
    empty_id.device_models.clear();
    empty_id.presets.clear();
    empty_id.blockers.clear();
    empty_id.accounts[0].id = String::new();
    assert!(apply(home, &data, &empty_id, false).is_err());
    assert!(accounts::load_in_dir(&data).accounts.is_empty());

    let mut long_token = payload();
    long_token.device_ids.clear();
    long_token.device_models.clear();
    long_token.presets.clear();
    long_token.blockers.clear();
    long_token.accounts[0].token = "t".repeat(600);
    assert!(apply(home, &data, &long_token, false).is_err());
    assert!(accounts::load_in_dir(&data).accounts.is_empty());
}

/// 中途失败要回滚：已写进去的设备号文件必须被删掉。
#[test]
fn failed_import_rolls_back() {
    let dir = TestDir::new("backup-rollback");
    let home = dir.home();
    let data = crate::api::session::data_dir_in(home);

    let mut payload = payload();
    payload.accounts.clear();
    payload.presets.clear();
    payload.blockers.clear();
    payload.device_models.clear();
    // 一个合法、一个非法：合法那个会先落盘，非法那个触发失败。
    payload.device_ids.clear();
    payload
        .device_ids
        .insert(String::new(), "0123456789abcdef0123456789abcdef".into());
    payload
        .device_ids
        .insert("zzz".into(), "not-a-device-id".into());

    let err = apply(home, &data, &payload, true).unwrap_err();
    assert!(err.message().contains("回滚"), "{}", err.message());
    assert!(
        !client::device_id_path_in(home, "").exists(),
        "导入前不存在的设备号文件，回滚后不该残留"
    );
}

/// 代理凭据不进迁移包：只留 `scheme://host:port`。
#[test]
fn proxy_credentials_are_stripped() {
    assert_eq!(
        sanitize_proxy("http://u:p@1.2.3.4:7890"),
        "http://1.2.3.4:7890"
    );
    assert_eq!(sanitize_proxy("socks5://127.0.0.1"), "socks5://127.0.0.1");
    assert_eq!(sanitize_proxy("  "), "");
}
