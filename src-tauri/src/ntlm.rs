//! NTLMv2 für die HTTP-Anmeldung an lokalen Exchange-Servern (MS-NLMP).
//!
//! Unterstützt Kanalbindung (`MsvAvChannelBindings`, „tls-server-end-point“) und MIC,
//! damit die Anmeldung auch mit aktiviertem „Extended Protection“ funktioniert
//! (Standard seit Exchange Server 2019 CU14). Kein LM/NTLMv1.
//! Passwörter und abgeleitete Schlüssel verlassen dieses Modul nicht und werden nie protokolliert.

use hmac::{Hmac, Mac};
use md4::{Digest, Md4};
use md5::Md5;
use sha2::{Sha256, Sha384, Sha512};

type HmacMd5 = Hmac<Md5>;

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

const NEGOTIATE_UNICODE: u32 = 0x0000_0001;
const REQUEST_TARGET: u32 = 0x0000_0004;
const NEGOTIATE_NTLM: u32 = 0x0000_0200;
const ALWAYS_SIGN: u32 = 0x0000_8000;
const EXTENDED_SESSIONSECURITY: u32 = 0x0008_0000;
const TARGET_INFO: u32 = 0x0080_0000;
const NEGOTIATE_VERSION: u32 = 0x0200_0000;
const NEGOTIATE_128: u32 = 0x2000_0000;
const NEGOTIATE_56: u32 = 0x8000_0000;

const CLIENT_FLAGS: u32 = NEGOTIATE_UNICODE
    | REQUEST_TARGET
    | NEGOTIATE_NTLM
    | ALWAYS_SIGN
    | EXTENDED_SESSIONSECURITY
    | TARGET_INFO
    | NEGOTIATE_VERSION
    | NEGOTIATE_128
    | NEGOTIATE_56;

/// Windows 10 (Build 19041), NTLMSSP-Revision 15
const VERSION: [u8; 8] = [10, 0, 0x61, 0x4A, 0, 0, 0, 15];

const AV_EOL: u16 = 0x0000;
const AV_FLAGS: u16 = 0x0006;
const AV_TIMESTAMP: u16 = 0x0007;
const AV_TARGET_NAME: u16 = 0x0009;
const AV_CHANNEL_BINDINGS: u16 = 0x000A;
const AV_FLAG_MIC: u32 = 0x0000_0002;

/// Anmeldedaten: „DOMÄNE\benutzer“ oder „benutzer@domäne.tld“ (UPN, Domäne leer).
pub struct Credentials {
    pub user: String,
    pub domain: String,
    pub password: String,
}

impl Credentials {
    pub fn parse(login: &str, password: &str) -> Self {
        let login = login.trim();
        match login.split_once('\\') {
            Some((domain, user)) => Credentials { user: user.into(), domain: domain.into(), password: password.into() },
            None => Credentials { user: login.into(), domain: String::new(), password: password.into() },
        }
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect()
}

fn hmac_md5(key: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut mac = HmacMd5::new_from_slice(key).expect("HMAC akzeptiert jede Schlüssellänge");
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().into()
}

fn nt_owf_v2(c: &Credentials) -> [u8; 16] {
    let nt_hash: [u8; 16] = Md4::digest(utf16(&c.password)).into();
    let ident = utf16(&(c.user.to_uppercase() + &c.domain));
    hmac_md5(&nt_hash, &[&ident])
}

/// Typ-1-Nachricht (NEGOTIATE).
pub fn negotiate() -> Vec<u8> {
    let mut m = Vec::with_capacity(40);
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&1u32.to_le_bytes());
    m.extend_from_slice(&CLIENT_FLAGS.to_le_bytes());
    // Domäne und Arbeitsstation leer (Länge 0, Offset hinter dem Kopf)
    for _ in 0..2 {
        m.extend_from_slice(&0u16.to_le_bytes());
        m.extend_from_slice(&0u16.to_le_bytes());
        m.extend_from_slice(&40u32.to_le_bytes());
    }
    m.extend_from_slice(&VERSION);
    m
}

/// Typ-2-Nachricht (CHALLENGE) des Servers.
pub struct Challenge {
    flags: u32,
    server_challenge: [u8; 8],
    target_info: Vec<u8>,
    raw: Vec<u8>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub fn parse_challenge(b: &[u8]) -> Option<Challenge> {
    if b.len() < 32 || &b[..8] != SIGNATURE || u32_at(b, 8)? != 2 {
        return None;
    }
    let flags = u32_at(b, 20)?;
    let server_challenge: [u8; 8] = b.get(24..32)?.try_into().ok()?;
    let target_info = if flags & TARGET_INFO != 0 && b.len() >= 48 {
        let len = u16_at(b, 40)? as usize;
        let off = u32_at(b, 44)? as usize;
        b.get(off..off + len)?.to_vec()
    } else {
        Vec::new()
    };
    Some(Challenge { flags, server_challenge, target_info, raw: b.to_vec() })
}

fn parse_av_pairs(b: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let (Some(id), Some(len)) = (u16_at(b, i), u16_at(b, i + 2)) {
        if id == AV_EOL {
            break;
        }
        let Some(v) = b.get(i + 4..i + 4 + len as usize) else { break };
        out.push((id, v.to_vec()));
        i += 4 + len as usize;
    }
    out
}

fn push_av(out: &mut Vec<u8>, id: u16, value: &[u8]) {
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value);
}

/// NTLMv2-Antwort: (NTProofStr, vollständige NT-Antwort, SessionBaseKey).
fn ntlmv2_response(
    owf: &[u8; 16],
    server_challenge: &[u8; 8],
    client_challenge: &[u8; 8],
    time: u64,
    av_pairs: &[u8],
) -> ([u8; 16], Vec<u8>, [u8; 16]) {
    let mut temp = vec![1u8, 1, 0, 0, 0, 0, 0, 0];
    temp.extend_from_slice(&time.to_le_bytes());
    temp.extend_from_slice(client_challenge);
    temp.extend_from_slice(&[0; 4]);
    temp.extend_from_slice(av_pairs);
    temp.extend_from_slice(&[0; 4]);
    let proof = hmac_md5(owf, &[server_challenge, &temp]);
    let session_key = hmac_md5(owf, &[&proof]);
    let mut nt = proof.to_vec();
    nt.extend_from_slice(&temp);
    (proof, nt, session_key)
}

/// Aktuelle Zeit im NTLM-Format (100-ns-Schritte seit 1601).
pub fn ntlm_time_now() -> u64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() / 100)
        .unwrap_or(0) as u64;
    unix + 116_444_736_000_000_000
}

/// Typ-3-Nachricht (AUTHENTICATE).
///
/// `channel_binding`: MD5 der gss_channel_bindings-Struktur (siehe [`channel_binding_hash`]);
/// `spn`: z. B. „HTTP/mail.firma.de“.
pub fn authenticate(
    creds: &Credentials,
    negotiate_msg: &[u8],
    ch: &Challenge,
    channel_binding: Option<[u8; 16]>,
    spn: &str,
    client_challenge: [u8; 8],
    now: u64,
) -> Vec<u8> {
    let pairs = parse_av_pairs(&ch.target_info);
    let server_time = pairs
        .iter()
        .find(|(id, v)| *id == AV_TIMESTAMP && v.len() == 8)
        .map(|(_, v)| u64::from_le_bytes(v[..8].try_into().unwrap_or([0; 8])));
    let with_mic = server_time.is_some();

    let mut flags_value = pairs
        .iter()
        .find(|(id, v)| *id == AV_FLAGS && v.len() == 4)
        .map(|(_, v)| u32::from_le_bytes(v[..4].try_into().unwrap_or([0; 4])))
        .unwrap_or(0);
    if with_mic {
        flags_value |= AV_FLAG_MIC;
    }
    let mut av = Vec::new();
    for (id, v) in &pairs {
        if !matches!(*id, AV_FLAGS | AV_CHANNEL_BINDINGS | AV_TARGET_NAME) {
            push_av(&mut av, *id, v);
        }
    }
    if flags_value != 0 {
        push_av(&mut av, AV_FLAGS, &flags_value.to_le_bytes());
    }
    push_av(&mut av, AV_CHANNEL_BINDINGS, &channel_binding.unwrap_or([0; 16]));
    if !spn.is_empty() {
        push_av(&mut av, AV_TARGET_NAME, &utf16(spn));
    }
    push_av(&mut av, AV_EOL, &[]);

    let owf = nt_owf_v2(creds);
    let (_, nt_response, session_key) =
        ntlmv2_response(&owf, &ch.server_challenge, &client_challenge, server_time.unwrap_or(now), &av);
    // Mit Zeitstempel des Servers: LMv2 wird als Nullen gesendet (MS-NLMP 3.1.5.1.2)
    let lm_response = if with_mic {
        vec![0u8; 24]
    } else {
        let mut lm = hmac_md5(&owf, &[&ch.server_challenge, &client_challenge]).to_vec();
        lm.extend_from_slice(&client_challenge);
        lm
    };

    let domain = utf16(&creds.domain);
    let user = utf16(&creds.user);
    let workstation: Vec<u8> = Vec::new();
    let flags = (ch.flags & CLIENT_FLAGS) | NEGOTIATE_UNICODE;

    const HEADER: usize = 88;
    let mut payload = Vec::new();
    let mut field = |data: &[u8]| -> [u8; 8] {
        let off = (HEADER + payload.len()) as u32;
        payload.extend_from_slice(data);
        let mut f = [0u8; 8];
        f[0..2].copy_from_slice(&(data.len() as u16).to_le_bytes());
        f[2..4].copy_from_slice(&(data.len() as u16).to_le_bytes());
        f[4..8].copy_from_slice(&off.to_le_bytes());
        f
    };
    let f_domain = field(&domain);
    let f_user = field(&user);
    let f_ws = field(&workstation);
    let f_lm = field(&lm_response);
    let f_nt = field(&nt_response);
    let f_key = field(&[]);

    let mut m = Vec::with_capacity(HEADER + payload.len());
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&3u32.to_le_bytes());
    m.extend_from_slice(&f_lm);
    m.extend_from_slice(&f_nt);
    m.extend_from_slice(&f_domain);
    m.extend_from_slice(&f_user);
    m.extend_from_slice(&f_ws);
    m.extend_from_slice(&f_key);
    m.extend_from_slice(&flags.to_le_bytes());
    m.extend_from_slice(&VERSION);
    m.extend_from_slice(&[0u8; 16]); // MIC, wird unten gesetzt
    m.extend_from_slice(&payload);

    if with_mic {
        // Ohne Schlüsselaustausch ist ExportedSessionKey = SessionBaseKey (NTLMv2)
        let mic = hmac_md5(&session_key, &[negotiate_msg, &ch.raw, &m]);
        m[72..88].copy_from_slice(&mic);
    }
    m
}

// ---------------------------------------------------------------------------
// Kanalbindung (RFC 5929 „tls-server-end-point“)
// ---------------------------------------------------------------------------

/// Liest ein DER-Element: (Tag, Inhalt, Rest).
fn der_next(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let first = *b.get(1)? as usize;
    let (len, start) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let content = b.get(start..start + len)?;
    Some((tag, content, &b[start + len..]))
}

/// OID des Signaturalgorithmus eines X.509-Zertifikats.
fn signature_oid(cert: &[u8]) -> Option<&[u8]> {
    let (_, cert_seq, _) = der_next(cert)?;
    let (_, _tbs, rest) = der_next(cert_seq)?;
    let (_, alg, _) = der_next(rest)?;
    let (tag, oid, _) = der_next(alg)?;
    (tag == 0x06).then_some(oid)
}

/// Hash des Serverzertifikats nach RFC 5929: Hash des Signaturalgorithmus, mindestens SHA-256.
fn cert_hash(cert: &[u8]) -> Vec<u8> {
    const SHA384_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C];
    const SHA512_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0D];
    const SHA384_ECDSA: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x03];
    const SHA512_ECDSA: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x04, 0x03, 0x04];
    match signature_oid(cert) {
        Some(o) if o == SHA384_RSA || o == SHA384_ECDSA => Sha384::digest(cert).to_vec(),
        Some(o) if o == SHA512_RSA || o == SHA512_ECDSA => Sha512::digest(cert).to_vec(),
        _ => Sha256::digest(cert).to_vec(),
    }
}

/// MD5 der gss_channel_bindings-Struktur für das Serverzertifikat (DER).
pub fn channel_binding_hash(cert_der: &[u8]) -> [u8; 16] {
    let mut app_data = b"tls-server-end-point:".to_vec();
    app_data.extend_from_slice(&cert_hash(cert_der));
    let mut s = vec![0u8; 16]; // Initiator-/Akzeptor-Adresstyp und -länge: 0
    s.extend_from_slice(&(app_data.len() as u32).to_le_bytes());
    s.extend_from_slice(&app_data);
    Md5::digest(&s).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn spec_creds() -> Credentials {
        Credentials { user: "User".into(), domain: "Domain".into(), password: "Password".into() }
    }

    /// Testvektoren aus MS-NLMP 4.2.4 (NTLMv2 Authentication)
    #[test]
    fn ms_nlmp_ntlmv2_vectors() {
        let owf = nt_owf_v2(&spec_creds());
        assert_eq!(owf.to_vec(), hex("0c868a403bfd7a93a3001ef22ef02e3f"));

        let av = hex("02000c0044006f006d00610069006e0001000c0053006500720076006500720000000000");
        let server: [u8; 8] = hex("0123456789abcdef").try_into().unwrap();
        let client = [0xaa; 8];
        let (proof, _, session_key) = ntlmv2_response(&owf, &server, &client, 0, &av);
        assert_eq!(proof.to_vec(), hex("68cd0ab851e51c96aabc927bebef6a1c"));
        assert_eq!(session_key.to_vec(), hex("8de40ccadbc14a82f15cb0ad0de95ca3"));
    }

    #[test]
    fn login_formats() {
        let c = Credentials::parse("FIRMA\\mmuster", "x");
        assert_eq!((c.domain.as_str(), c.user.as_str()), ("FIRMA", "mmuster"));
        let c = Credentials::parse("m.muster@firma.de", "x");
        assert_eq!((c.domain.as_str(), c.user.as_str()), ("", "m.muster@firma.de"));
    }

    fn challenge_with_timestamp() -> Vec<u8> {
        let mut ti = Vec::new();
        push_av(&mut ti, 2, &utf16("FIRMA"));
        push_av(&mut ti, AV_TIMESTAMP, &42u64.to_le_bytes());
        push_av(&mut ti, AV_EOL, &[]);
        let mut m = SIGNATURE.to_vec();
        m.extend_from_slice(&2u32.to_le_bytes());
        m.extend_from_slice(&[0, 0, 0, 0, 56, 0, 0, 0]); // Zielname leer
        m.extend_from_slice(&(CLIENT_FLAGS).to_le_bytes());
        m.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        m.extend_from_slice(&[0; 8]);
        m.extend_from_slice(&(ti.len() as u16).to_le_bytes());
        m.extend_from_slice(&(ti.len() as u16).to_le_bytes());
        m.extend_from_slice(&56u32.to_le_bytes());
        m.extend_from_slice(&VERSION);
        m.extend_from_slice(&ti);
        m
    }

    #[test]
    fn authenticate_message_layout() {
        let neg = negotiate();
        assert_eq!(neg.len(), 40);
        let ch = parse_challenge(&challenge_with_timestamp()).expect("Challenge");
        let cb = channel_binding_hash(b"kein echtes Zertifikat");
        let msg = authenticate(&spec_creds(), &neg, &ch, Some(cb), "HTTP/mail.firma.de", [0xaa; 8], 0);
        assert_eq!(&msg[..8], SIGNATURE);
        assert_eq!(u32_at(&msg, 8), Some(3));
        // MIC ist gesetzt (Zeitstempel vorhanden) und die NT-Antwort enthält Kanalbindung und SPN
        assert_ne!(&msg[72..88], &[0u8; 16]);
        let nt_len = u16_at(&msg, 20).unwrap() as usize;
        let nt_off = u32_at(&msg, 24).unwrap() as usize;
        let nt = &msg[nt_off..nt_off + nt_len];
        let av = parse_av_pairs(&nt[16 + 28..]);
        assert!(av.iter().any(|(id, v)| *id == AV_CHANNEL_BINDINGS && v.as_slice() == cb));
        assert!(av.iter().any(|(id, v)| *id == AV_TARGET_NAME && *v == utf16("HTTP/mail.firma.de")));
        assert!(av.iter().any(|(id, v)| *id == AV_FLAGS && v.as_slice() == AV_FLAG_MIC.to_le_bytes()));
        // Zeit des Servers wird übernommen
        assert_eq!(&nt[24..32], &42u64.to_le_bytes());
        // LM-Antwort sind 24 Nullen
        let lm_off = u32_at(&msg, 16).unwrap() as usize;
        assert_eq!(&msg[lm_off..lm_off + 24], &[0u8; 24]);
    }

    #[test]
    fn der_signature_algorithm() {
        // Minimales Gerüst: SEQUENCE { SEQUENCE {} , SEQUENCE { OID sha384WithRSA } }
        let oid = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0C];
        let mut alg = vec![0x06, oid.len() as u8];
        alg.extend_from_slice(&oid);
        let mut inner = vec![0x30, 0x00, 0x30, alg.len() as u8];
        inner.extend_from_slice(&alg);
        let mut cert = vec![0x30, inner.len() as u8];
        cert.extend_from_slice(&inner);
        assert_eq!(signature_oid(&cert), Some(&oid[..]));
        assert_eq!(cert_hash(&cert).len(), 48);
    }
}
