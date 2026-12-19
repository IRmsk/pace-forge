//! 响应解密与验签（NetSecKit 4.2.4）。
//!
//! 服务端响应结构：
//!
//! ```json
//! {"r":"<AES密文b64>","s":"<RSA签名b64>","v":101}
//! ```
//!
//! 解密流程：
//! 1. `v` 必须是 101
//! 2. 用会话派生的 `response_key` 做 AES-128-CBC 解密（IV 全零），去 PKCS#7
//! 3. 用响应公钥验 `s`：签名是 MD5(明文) 的 PKCS#1 v1.5 原始签名
//! 4. 内层是 `{"data":"<业务JSON的b64>"}`，解出来才是业务数据
//!
//! **验签默认强制**（fail-closed）：验不过就报错，不返回可能被篡改的数据。
//! 这与上游实现一致——宁可失败，也不要静默接受一个来路不明的响应。

use crate::error::{Error, ErrorKind};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
use md5::{Digest, Md5};
use rsa::RsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;

use super::consts::RESP_VERIFY_SPKI_B64;
use super::envelope::SessionKeys;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// 解密后的响应。
#[derive(Debug, Clone)]
pub struct DecryptedResponse {
    /// 业务 JSON 原文（已从 base64 解出）。
    pub body: String,
    /// 验签是否通过。`require_signature=false` 时为 `None`。
    pub signature_ok: Option<bool>,
}

/// 解密响应。
///
/// `require_signature = true` 时验签失败直接返回 Err（fail-closed）。
///
/// # Errors
///
/// 失败时返回 [`Error`]：`ErrorKind` 区分登录态、限频、网络、厂商拒绝、围栏几何
/// 与本机 IO，调用方按类别决定提示与是否重试。
pub fn open(
    wire: &str,
    session: &SessionKeys,
    require_signature: bool,
) -> Result<DecryptedResponse, Error> {
    let v: serde_json::Value = serde_json::from_str(wire)
        .map_err(|e| ErrorKind::protocol(format!("响应不是合法 JSON: {e}")))?;

    // 1. 版本校验
    let ver = v.get("v").and_then(serde_json::Value::as_i64);
    if ver != Some(101) {
        return Err(ErrorKind::protocol(format!(
            "响应版本不是 101，实为 {ver:?}"
        )));
    }

    // 2. AES 解密
    let r = v
        .get("r")
        .and_then(|x| x.as_str())
        .ok_or_else(|| ErrorKind::protocol("响应缺 r 字段".into()))?;
    let cipher = B64
        .decode(r)
        .map_err(|e| ErrorKind::protocol(format!("r 不是合法 base64: {e}")))?;
    let plain_padded = Aes128CbcDec::new_from_slices(&session.response_key, &[0u8; 16])
        .map_err(|e| ErrorKind::protocol(format!("AES 初始化失败: {e}")))?
        .decrypt_padded_vec::<Pkcs7>(&cipher)
        .map_err(|_| ErrorKind::protocol("PKCS#7 去填充失败（响应 key 不匹配？）".into()))?;

    // 3. 验签
    let signature_ok = match v.get("s").and_then(|x| x.as_str()) {
        Some(s) if !s.is_empty() => {
            let ok = verify_signature(&plain_padded, s)?;
            if require_signature && !ok {
                return Err(ErrorKind::protocol(
                    "响应签名校验失败，数据可能被篡改".into(),
                ));
            }
            Some(ok)
        }
        _ => {
            if require_signature {
                return Err(ErrorKind::protocol(
                    "响应缺 s 字段，强制验签模式下不接受".into(),
                ));
            }
            None
        }
    };

    // 4. 内层 data
    let inner: serde_json::Value = serde_json::from_slice(&plain_padded)
        .map_err(|e| ErrorKind::protocol(format!("内层明文不是 JSON: {e}")))?;
    let data_b64 = inner
        .get("data")
        .and_then(|x| x.as_str())
        .ok_or_else(|| ErrorKind::protocol("内层缺 data 字段".into()))?;
    let body_bytes = B64
        .decode(data_b64)
        .map_err(|e| ErrorKind::protocol(format!("data 不是合法 base64: {e}")))?;
    let body = String::from_utf8_lossy(&body_bytes).into_owned();

    Ok(DecryptedResponse { body, signature_ok })
}

/// 校验 RSA 签名（PKCS#1 v1.5，摘要为 MD5）。
///
/// 手工做模幂与填充检查，而不是走 `rsa` crate 的 `VerifyingKey`——
/// 因为后者要求摘要类型实现 `AssociatedOid`，而我们要精确复刻服务端的
/// 「MD5 + PKCS#1 v1.5 原始签名」语义。
fn verify_signature(plaintext: &[u8], sig_b64: &str) -> Result<bool, Error> {
    let der = B64
        .decode(RESP_VERIFY_SPKI_B64)
        .map_err(|e| ErrorKind::protocol(format!("响应公钥 base64 解码失败: {e}")))?;
    let pubkey = RsaPublicKey::from_public_key_der(&der)
        .map_err(|e| ErrorKind::protocol(format!("响应公钥解析失败: {e}")))?;

    let sig = B64
        .decode(sig_b64)
        .map_err(|e| ErrorKind::protocol(format!("s 不是合法 base64: {e}")))?;
    let block_size = pubkey.n().bits().div_ceil(8);
    if sig.len() != block_size {
        return Err(ErrorKind::protocol(format!(
            "签名长度 {} 与模数 {} 字节不匹配",
            sig.len(),
            block_size
        )));
    }

    let sig_int = rsa::BigUint::from_bytes_be(&sig);
    let recovered = sig_int.modpow(pubkey.e(), pubkey.n());
    let recovered_bytes = right_pad_to(&recovered.to_bytes_be(), block_size);

    let mut h = Md5::new();
    h.update(plaintext);
    let expected = h.finalize();
    Ok(pkcs1_v15_md5_matches(&recovered_bytes, &expected))
}

/// PKCS#1 v1.5 的 MD5 `DigestInfo` 前缀（DER：`SEQUENCE { AlgorithmIdentifier, OCTET STRING }`）。
const MD5_DIGEST_INFO_PREFIX: &[u8] = &[
    0x30, 0x20, 0x30, 0x0C, 0x06, 0x08, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x02, 0x05, 0x05, 0x00,
    0x04, 0x10,
];

/// 校验一个 PKCS#1 v1.5 签名块的完整内容：`0x00 0x01 0xFF... 0x00 T`。
///
/// `T` 只接受两种精确长度：裸 MD5（16 字节）或 `MD5_DIGEST_INFO_PREFIX` + MD5
/// （34 字节）。原来只比「末尾 16 字节」，`T` 后面随便跟垃圾、或前缀任意长都
/// 能过；这里收紧成逐字节完整匹配，填充串也要求至少 8 个 `0xFF` 且全为 `0xFF`。
fn pkcs1_v15_md5_matches(em: &[u8], expected: &[u8]) -> bool {
    if !em.starts_with(&[0x00, 0x01]) {
        return false;
    }
    let sep = match em[2..].iter().position(|&b| b == 0x00) {
        Some(i) => i + 2,
        None => return false,
    };
    // PKCS#1 v1.5: PS 至少 8 字节 0xFF（索引 2..sep），即 sep >= 10。
    if sep < 10 || !em[2..sep].iter().all(|&b| b == 0xFF) {
        return false;
    }
    let t = &em[sep + 1..];
    if t.len() == expected.len() {
        t == expected
    } else if t.len() == MD5_DIGEST_INFO_PREFIX.len() + expected.len() {
        t.starts_with(MD5_DIGEST_INFO_PREFIX) && &t[MD5_DIGEST_INFO_PREFIX.len()..] == expected
    } else {
        false
    }
}

fn right_pad_to(v: &[u8], size: usize) -> Vec<u8> {
    if v.len() >= size {
        return v[v.len() - size..].to_vec();
    }
    let mut out = vec![0u8; size - v.len()];
    out.extend_from_slice(v);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_version() {
        let s = SessionKeys::generate();
        let wire = r#"{"r":"AAAA","s":"","v":100}"#;
        let err = open(wire, &s, false).unwrap_err();
        assert!(err.to_string().contains("101"), "应提示版本不符: {err}");
    }

    #[test]
    fn rejects_garbage() {
        let s = SessionKeys::generate();
        assert!(open("not json", &s, false).is_err());
    }

    #[test]
    fn requires_signature_when_asked() {
        let s = SessionKeys::generate();
        let wire = r#"{"r":"AAAA","s":"","v":101}"#;
        assert!(open(wire, &s, true).is_err(), "强制验签时缺 s 必须失败");
    }

    fn sig_block(t: &[u8]) -> Vec<u8> {
        let mut block = vec![0x00, 0x01];
        let pad = 128 - 3 - t.len();
        block.extend(std::iter::repeat_n(0xFF, pad));
        block.push(0x00);
        block.extend_from_slice(t);
        block
    }

    /// 验签必须按**字节**完整匹配两种 PKCS#1 `T` 形态：裸 MD5 或 DigestInfo+MD5。
    ///
    /// 原实现比的是 32 字符 hex 字符串的字节，恒为 false；后来改成「只比末尾
    /// 16 字节」，又会放过 `T` 后带垃圾、前缀不对的块。这里把收紧跟死。
    #[test]
    fn pkcs1_v15_accepts_only_exact_raw_or_digestinfo_blocks() {
        let md5: [u8; 16] = [
            0x9e, 0x10, 0x7d, 0xd2, 0x9a, 0x2b, 0x4c, 0x5e, 0x11, 0x63, 0x8f, 0xa1, 0x7c, 0x3d,
            0x0b, 0x94,
        ];
        assert!(
            pkcs1_v15_md5_matches(&sig_block(&md5), &md5),
            "裸 MD5 必须通过"
        );

        let mut digestinfo = MD5_DIGEST_INFO_PREFIX.to_vec();
        digestinfo.extend_from_slice(&md5);
        assert_eq!(digestinfo.len(), 34, "DigestInfo 形态应为 18+16 字节");
        assert!(
            pkcs1_v15_md5_matches(&sig_block(&digestinfo), &md5),
            "DigestInfo 形态必须通过"
        );

        // 旧口径的 hex 字符串字节：不能通过
        let hex_bytes = b"9e107dd29a2b4c5e11638fa17c3d0b94";
        assert!(!pkcs1_v15_md5_matches(&sig_block(hex_bytes), &md5));

        // T 末尾多带一个字节（旧实现只比末尾 16 字节会误放行）
        let mut trailing = md5.to_vec();
        trailing.push(0x00);
        assert!(!pkcs1_v15_md5_matches(&sig_block(&trailing), &md5));

        // DigestInfo 长度的前缀但内容不对
        let mut bad_prefix = vec![0xAA; MD5_DIGEST_INFO_PREFIX.len()];
        bad_prefix.extend_from_slice(&md5);
        assert!(!pkcs1_v15_md5_matches(&sig_block(&bad_prefix), &md5));

        // 填充串少于 8 个 0xFF
        let mut short_pad = vec![0x00, 0x01];
        short_pad.extend(std::iter::repeat_n(0xFF, 7));
        short_pad.push(0x00);
        short_pad.extend_from_slice(&md5);
        assert!(!pkcs1_v15_md5_matches(&short_pad, &md5));

        // 填充串里混进非 0xFF
        let mut bad_pad = sig_block(&md5);
        bad_pad[5] = 0xFE;
        assert!(!pkcs1_v15_md5_matches(&bad_pad, &md5));
    }
}
