use super::*;
use crate::test_support::{TestDir, assert_isolated};

/// 硬件头开关：**默认空串**（7.4.21 硬编码 `""`），设 `derived` 才发假值。
#[test]
fn hw_headers_default_empty_derived_on_demand() {
    assert_eq!(
        hw_id("abc"),
        "",
        "默认必须是空串（与 7.4.21 的 getHeaderMap 一致）"
    );
    // 配置注入（Guard 互斥，多个用 Guard 的测试不会互相覆盖）
    let _g = crate::config::Guard::replace(crate::config::Config {
        device: crate::config::Device {
            hw_headers: crate::config::HwHeaders::Derived,
            ..Default::default()
        },
        ..Default::default()
    });
    assert_eq!(hw_id("abc"), "abc", "derived 时应发派生假值");
}

/// 回归（issue #16）：IMEI 必须 15 位并通过 Luhn。
///
/// 原来取 15 个数字再加 "86" 前缀，`0<13` 只补不截，产出 17 位，
/// 任何校验面前都是非法值。DeviceId 不受影响，仍是持久化那个。
#[test]
fn imei_is_15_digits_and_luhn_valid() {
    let td = TestDir::new("imei");
    let p = DeviceProfile::for_account_in(td.home(), "scope");
    assert_eq!(p.imei.len(), 15, "IMEI 位数不对: {}", p.imei);
    assert!(
        p.imei.chars().all(|c| c.is_ascii_digit()),
        "IMEI 含非数字: {}",
        p.imei
    );
    // 整串 Luhn：从右往左第二位起翻倍，总和须被 10 整除。
    let digits: Vec<u8> = p.imei.chars().map(|c| c as u8 - b'0').collect();
    let mut sum = 0u32;
    for (i, d) in digits.iter().rev().enumerate() {
        let mut v = u32::from(*d);
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    assert_eq!(sum % 10, 0, "Luhn 校验不通过: {}", p.imei);
    assert_eq!(
        luhn_check_digit(&[4, 9, 0, 1, 5, 4, 2, 0, 3, 2, 3, 7, 5, 1]),
        8
    );
}

/// 服务端集群故障要在**解密之前**就认出来。
///
/// `expect_ok` 里那条 -10000 的说明要求响应能正常解密成业务 JSON。
/// 实际故障时后端把注册中心的异常原样透传，可能是 HTTP 5xx、可能没有
/// 加密信封、也可能信封不完整导致解密失败——三种都走不到 `expect_ok`，
/// 用户只剩「解密失败 / HTTP 500」可看，然后又去换网络重装。
#[test]
fn server_fault_recognized_before_decrypt() {
    let reg = r#"Forbid consumer 10.0.50.83 access service com.iydsj.server.basicuser.service.UserBasicService from registry 10.0.30.34:2181. Please check registry access list (whitelist/blacklist)"#;
    // 带错误码
    let h = server_fault_hint(r#"{"error":-10000,"message":"x"}"#, 200);
    assert!(h.is_some(), "error=-10000 要在解密前被认出");
    let h = h.unwrap();
    assert!(h.contains("跟你这边无关"), "要排除本地问题: {h}");
    // 只有注册中心那句
    assert!(
        server_fault_hint(reg, 502).is_some(),
        "只有 Forbid consumer 那句也要认"
    );
    // HTTP 5xx + 那句话，状态码要带进提示
    let h = server_fault_hint(reg, 503).unwrap();
    assert!(h.contains("503"), "要带上真实状态码: {h}");
    // 正常响应不能被误判
    assert!(server_fault_hint(r#"{"error":10000,"message":"成功"}"#, 200).is_none());
    assert!(server_fault_hint("plain ok", 200).is_none());
    // 明文 10000（不带负号）不是故障
    assert!(server_fault_hint(r#"{"error":10000}"#, 200).is_none());
    // 错误码要精确匹配，不能是子串：-100001 不是 -10000
    assert!(server_fault_hint(r#"{"error":-100001,"message":"x"}"#, 200).is_none());
    assert!(server_fault_hint("upstream returned code -100001", 502).is_none());
    assert!(server_fault_hint(r#"{"error":-20000}"#, 200).is_none());
    // 纯文本里完整的 -10000 仍能认出
    assert!(server_fault_hint("error=-10000 from gateway", 502).is_some());
}

#[test]
fn nonce_is_uuid_v4_format() {
    let u = uuid_v4();
    assert_eq!(
        u.len(),
        36,
        "nonce 必须是 36 字符 UUID，否则安全接口返回空 body"
    );
    assert_eq!(u.matches('-').count(), 4);
}

/// 派生 MAC 必须是合法的单播 + 本地管理地址：首字节 bit0 为 0、bit1 为 1。
/// 原实现只置了 bit1 没清 bit0，约一半 scope 会派生出组播地址。
#[test]
fn derived_macs_are_unicast_and_locally_administered() {
    let t = TestDir::new("client-mac-bits");
    for i in 0..32 {
        let scope = format!("scope-{i}");
        let d = DeviceProfile::for_account_in(t.home(), &scope);
        for mac in [&d.wifi_mac, &d.bl_mac] {
            let first = u8::from_str_radix(&mac[0..2], 16).unwrap();
            assert_eq!(first & 0x01, 0, "MAC 首字节不能是组播地址: {mac}");
            assert_eq!(first & 0x02, 0x02, "MAC 应是本地管理地址: {mac}");
        }
    }
}

#[test]
fn device_id_is_32_hex() {
    // 必须注入临时目录：DeviceProfile::default() 会读/写真实
    // `$HOME/.pace-forge-device-id`，测试不能碰。
    let t = TestDir::new("client-device-id");
    let d = DeviceProfile::default_in(t.home());
    assert_eq!(d.device_id.len(), 32);
    assert!(d.device_id.chars().all(|c| c.is_ascii_hexdigit()));
}

/// 设备标识必须落在注入目录里，且同一 scope 反复读得到同一个值。
#[test]
fn device_id_is_persisted_in_isolated_dir() {
    let t = TestDir::new("client-device-persist");
    let a = persistent_device_id_in(t.home(), "13800000000");
    let path = device_id_path_in(t.home(), "13800000000");
    assert!(path.exists(), "首次应落盘: {}", path.display());
    assert!(
        path.starts_with(t.home()),
        "设备标识必须写在注入基目录下，而不是 .pace-forge/ 里"
    );
    assert_eq!(
        path.parent().unwrap(),
        t.home(),
        "设备标识是数据目录的**同级文件**，不是目录内文件"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "设备标识文件权限必须是 600");
    }
    assert_eq!(
        persistent_device_id_in(t.home(), "13800000000"),
        a,
        "同一 scope 必须稳定"
    );
    assert_ne!(
        persistent_device_id_in(t.home(), "13900000000"),
        a,
        "不同 scope 必须是不同设备标识"
    );
}

/// 升级迁移（#101/#102）：默认设备文件存在时，升级后第一个登录的账号
/// 沿用旧设备，避免服务端判「换手机」撞 10121；第二个账号必须拿新设备，
/// 不能把同一台设备复制给所有账号。
#[test]
fn first_scoped_account_inherits_default_device_once() {
    let t = TestDir::new("client-device-migrate");
    let old_id = "0123456789abcdef0123456789abcdef";
    let default_path = device_id_path_in(t.home(), "");
    std::fs::write(&default_path, old_id).unwrap();

    // 第一个账号：沿用默认设备
    assert_eq!(persistent_device_id_in(t.home(), "13800000000"), old_id);
    assert!(t.home().join(".pace-forge-device-migrated").exists());

    // 第二个账号：必须是新设备，不能再拿到默认值
    let second = persistent_device_id_in(t.home(), "13900000000");
    assert_ne!(second, old_id, "默认设备只能迁移给第一个账号");
    assert_eq!(second.len(), 32);

    // 第一个账号重复读仍稳定
    assert_eq!(persistent_device_id_in(t.home(), "13800000000"), old_id);
}

/// 迁移写账号设备文件失败时，要把刚占的 marker 撤回：否则下次启动不再迁移，
/// 会生成全新的 `device_id`，服务端判换设备 10121。
#[test]
fn migration_marker_is_rolled_back_when_device_write_fails() {
    let t = TestDir::new("client-device-migrate-rollback");
    let old_id = "0123456789abcdef0123456789abcdef";
    std::fs::write(device_id_path_in(t.home(), ""), old_id).unwrap();
    // 在账号设备文件的路径上放一个目录，让写盘必然失败。
    let blocked = device_id_path_in(t.home(), "13800000000");
    std::fs::create_dir(&blocked).unwrap();

    assert_eq!(persistent_device_id_in(t.home(), "13800000000"), old_id);
    assert!(
        !t.home().join(".pace-forge-device-migrated").exists(),
        "写盘失败必须撤回 marker，下次才能重试迁移"
    );

    // 障碍移除后重试：仍然继承默认设备并正常落盘。
    std::fs::remove_dir(&blocked).unwrap();
    assert_eq!(persistent_device_id_in(t.home(), "13800000000"), old_id);
    assert!(t.home().join(".pace-forge-device-migrated").exists());
    assert_eq!(
        std::fs::read_to_string(device_id_path_in(t.home(), "13800000000"))
            .unwrap()
            .trim(),
        old_id
    );
}

/// 迁移认领必须是原子的：多个账号同时首次登录，默认设备只能给其中一个。
#[test]
fn migration_hands_the_default_device_to_exactly_one_account() {
    let t = TestDir::new("client-device-migrate-race");
    let old_id = "0123456789abcdef0123456789abcdef";
    std::fs::write(device_id_path_in(t.home(), ""), old_id).unwrap();

    let base = t.home().to_path_buf();
    let handles: Vec<_> = ["13800000000", "13900000000", "13812348888"]
        .iter()
        .map(|scope| {
            let base = base.clone();
            let scope = (*scope).to_string();
            std::thread::spawn(move || persistent_device_id_in(&base, &scope))
        })
        .collect();
    let ids: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();

    assert_eq!(
        ids.iter().filter(|id| *id == old_id).count(),
        1,
        "默认设备只能迁移给一个账号，其余必须是各自新生成的"
    );
    assert!(ids.iter().all(|id| id.len() == 32));
}

/// 没有默认设备文件（全新安装）时不迁移，直接生成账号专属设备。
#[test]
fn migration_skipped_without_default_device() {
    let t = TestDir::new("client-device-migrate-fresh");
    let id = persistent_device_id_in(t.home(), "13800000000");
    assert_eq!(id.len(), 32);
    assert!(!t.home().join(".pace-forge-device-migrated").exists());
}

/// 旧 bug 留下的 uid 作用域孤儿文件不能挡住迁移：它们从来不是稳定设备。
#[test]
fn orphan_uid_files_do_not_block_migration() {
    let t = TestDir::new("client-device-migrate-orphan");
    let old_id = "fedcba9876543210fedcba9876543210";
    std::fs::write(device_id_path_in(t.home(), ""), old_id).unwrap();
    // 模拟旧路径按 uid 派生出的孤儿文件
    std::fs::write(device_id_path_in(t.home(), "some-uid"), old_id).unwrap();

    assert_eq!(persistent_device_id_in(t.home(), "13800000000"), old_id);
}

/// 设备标识落盘失败时本次运行仍要拿到合法的 32 位 hex id，不能 panic。
#[test]
#[cfg(unix)]
fn device_id_survives_persist_failure() {
    use std::os::unix::fs::PermissionsExt;
    let t = TestDir::new("client-device-ro");
    let ro = t.home().join("ro");
    std::fs::create_dir_all(&ro).unwrap();
    std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o500)).unwrap();

    let id = persistent_device_id_in(&ro, "scope-x");
    assert_eq!(id.len(), 32);
    assert!(id.chars().all(|c| c.is_ascii_hexdigit()));

    // 还原权限，便于临时目录清理
    let _ = std::fs::set_permissions(&ro, PermissionsExt::from_mode(0o700));
}

#[test]
fn headers_include_signature_and_envelope() {
    let t = TestDir::new("client-headers");
    let c = Client::new(DeviceProfile::for_account_in(t.home(), "u1"));
    let (headers, session) = c.build_headers().unwrap();
    let keys: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
    assert!(keys.contains(&"tokenSign"), "缺 tokenSign");
    assert!(keys.contains(&"headerSign"), "缺 headerSign");
    assert!(keys.contains(&"DeviceId"), "缺 DeviceId");
    // headerSign 必须是信封结构
    let h = headers
        .iter()
        .find(|(k, _)| k == "headerSign")
        .map(|(_, v)| v)
        .unwrap();
    let v: Value = serde_json::from_str(h).unwrap();
    assert_eq!(v["p"], "101");
    assert_eq!(session.response_key.len(), 16);
}

#[test]
fn device_summary_matches_the_headers_actually_sent() {
    // 摘要必须描述**线上实际发的那一份**：`hw_id()` 把硬件标识清成空串这层
    // 也得体现，否则日志和报文对不上，对照就没意义了。
    let t = TestDir::new("client-device-summary");
    let mut d = DeviceProfile::for_account_in(t.home(), "13812348888");
    d.device_id = "0123456789abcdef0123456789abcdef".into();
    let c = Client::new(d);
    let (headers, _session) = c.build_headers().unwrap();
    for (key, value) in c.device_pairs() {
        let sent = headers
            .iter()
            .find(|(k, _)| k == &key)
            .unwrap_or_else(|| panic!("{key} 没有真的发出去"));
        assert_eq!(&sent.1, &value, "{key} 摘要与实发值不一致");
    }
    let line = c.device_log_line();
    assert!(line.starts_with("[device] "));
    assert!(line.contains("DeviceId=0123…cdef"), "{line}");
    assert!(!line.contains("0123456789abcdef0123456789abcdef"), "{line}");
    assert!(!line.contains("13812348888"), "{line}");
}

#[test]
fn dumped_headers_never_carry_credentials() {
    let t = TestDir::new("client-dump-headers");
    let c = Client::new(DeviceProfile::for_account_in(t.home(), "dump")).with_credentials(
        Credentials {
            uid: Some("123".into()),
            token: Some("tok-secret".into()),
            unid: Some("unid-secret".into()),
        },
    );
    let all = c.dump_headers().unwrap();
    let text = format!("{all:?}");
    assert!(!text.contains("tok-secret"), "{text}");
    assert!(!text.contains("uid: Some"), "{text}");
    // uid 的值不能出现（"123" 太短会被别的字段撞上，这里换成看整条）
    assert!(
        all.iter().any(|(k, v)| k == "token" && v == "<redacted>"),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|(k, v)| k == "tokenSign" && v == "<redacted>"),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|(k, v)| k == "headerSign" && v == "<redacted>"),
        "{all:?}"
    );
    assert!(
        all.iter().any(|(k, v)| k == "IMEI" && v == "empty"),
        "{all:?}"
    );
}

#[test]
fn headers_carry_credentials_when_set() {
    let t = TestDir::new("client-creds");
    let c =
        Client::new(DeviceProfile::for_account_in(t.home(), "u1")).with_credentials(Credentials {
            uid: Some("123".into()),
            token: Some("tok".into()),
            unid: Some("88".into()),
        });
    let (headers, _) = c.build_headers().unwrap();
    assert!(headers.iter().any(|(k, v)| k == "uid" && v == "123"));
    assert!(headers.iter().any(|(k, v)| k == "token" && v == "tok"));
}

/// issue #138：`message=token有误或缓存中token不存在`（**没有业务码**）
/// 必须归 `Auth`，不能落成 `Protocol`——否则控制台按 502 显示「业务错误」、
/// 调度器把它当可重试的上游故障、账号列表还写着「已登录」。
#[test]
fn token_rejection_without_code_is_auth() {
    let e = expect_ok(r#"{"message":"token有误或缓存中token不存在"}"#).unwrap_err();
    assert!(
        matches!(e, ErrorKind::Auth(_)),
        "无码的 token 拒绝要归 Auth，实际 {e:?}"
    );
    assert_eq!(e.http_status(), 401);
    assert_eq!(e.kind_name(), "auth");
    assert!(e.to_string().contains("重新登录"), "要给出下一步：{e}");
}

/// 同样是「无业务码」，但不是凭据问题的文案不能被误判成掉登录。
#[test]
fn other_codeless_messages_stay_protocol() {
    for msg in ["不在有效时段", "设备异常", "参数不合法"] {
        let body = format!(r#"{{"message":"{msg}"}}"#);
        let e = expect_ok(&body).unwrap_err();
        assert!(
            matches!(e, ErrorKind::Protocol { .. }),
            "{msg} 不该判成登录失效：{e:?}"
        );
    }
    // token 出现但没有否定词，也不算
    assert!(!session_rejected("token 校验通过"));
    assert!(session_rejected("缓存中token不存在"));
    assert!(session_rejected("Token已过期，请重新登录"));
}

#[test]
fn expect_ok_accepts_10000() {
    assert!(expect_ok(r#"{"error":10000,"message":"成功","data":1}"#).is_ok());
    assert!(expect_ok(r#"{"error":10121,"message":"设备异常"}"#).is_err());
}

/// `-10000` 必须被判成**服务端故障**，而且提示里要明确说「跟你无关」。
///
/// 真实的报文长这样（issue #3 里贴出来的原文）：错误码是负数，`message`
/// 里塞着 dubbo 的 `Forbid consumer ... from registry ...:2181`。用户看到
/// 这种信息的默认反应是重装、换号、挂代理，全都是白费。
#[test]
fn server_fault_is_explained_not_just_reported() {
    let body = r#"{"error":-10000,"message":"Forbid consumer 10.0.50.83 access service com.iydsj.server.basicuser.service.UserBasicService from registry 10.0.30.34:2181. Please check registry access list (whitelist/blacklist)"}"#;
    let e = expect_ok(body).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("-10000"), "要带上原始错误码，方便搜：{text}");
    assert!(text.contains("服务端"), "要说明是服务端的问题：{text}");
    assert!(
        text.contains("无关") && text.contains("没有用"),
        "必须明确劝阻换网络/换账号/重装：{text}"
    );
    // 集群故障是厂商侧问题，归类为 Protocol 并带上厂商码
    assert!(
        matches!(
            e,
            ErrorKind::Protocol {
                code: Some(-10000),
                ..
            }
        ),
        "归类: {e:?}"
    );
    // 别的非零码仍然走分类：10121 归设备锁，不被集群故障吞掉
    let e2 = expect_ok(r#"{"error":10121,"message":"设备异常"}"#).unwrap_err();
    assert!(
        matches!(e2, ErrorKind::DeviceLock(_)),
        "10121 应归类为设备锁：{e2}"
    );
}

/// 护栏：设备标识的注入路径**绝不能**是真实 `$HOME/.pace-forge-device-id*`。
///
/// 模式与 `session::tests::test_data_dir_is_isolated_from_real_home` 一致。
/// 注意设备标识是 `$HOME` 下的**同级文件**，不在 `.pace-forge/` 目录里，
/// 所以这里单独断言它的基目录不能是真实 `$HOME`。
#[test]
fn device_id_path_is_isolated_from_real_home() {
    let t = TestDir::new("client-isolated");
    assert_isolated(&t.data(), "设备标识注入基目录");
    let injected = device_id_path_in(t.home(), "");
    let real = device_id_path_in(&crate::test_support::real_home(), "");
    assert_ne!(injected, real, "注入路径不能等于生产默认路径");
    assert_eq!(injected.file_name().unwrap(), ".pace-forge-device-id");
    assert_eq!(
        injected.parent().unwrap(),
        t.home(),
        "设备标识必须写在注入基目录下"
    );
}
