//! Local passwords only. Serialize verification on the user row across all nodes.
use crate::{auth::{self, Login, Purpose}, db::Conn};
use anyhow::Result;
use data_encoding::{BASE32_NOPAD, BASE64};
use ring::{hmac, rand::{SecureRandom, SystemRandom}};
use serde_json::{json, Value as J};

fn digits(seed: &[u8], counter: i64) -> String {
    let mac = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, seed), &counter.to_be_bytes());
    let at = (mac.as_ref()[19] & 15) as usize;
    let n = u32::from_be_bytes(mac.as_ref()[at..at+4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", n % 1_000_000)
}

/// A challenge issues no cookie. Only the final attempt counts as a sign-in.
pub fn check(c: &mut Conn, name: &str, hash: String, purpose: Purpose, recovery: &mut Vec<String>) -> Result<Option<Login>> {
    let mut t = c.transaction()?;
    let Some(r) = t.query_opt("select username,otp,otp_last,otp_codes,case when otp_until>now() then otp_pending end,
        exists(select from pp_setting where key='two-step' and value ? u.role)
        from pp_user u where lower(username)=lower($1) and password=$2 and active for update", &[&name,&hash])? else { return Ok(Some(Login::Wrong)) };
    let name: String = r.get(0);
    let active: Option<Vec<u8>> = r.get(1);
    let mut codes: Vec<String> = serde_json::from_value(r.get(3))?;
    let required: bool = r.get(5);
    let j = match purpose { Purpose::Browser(j) => j, _ => &J::Null };
    if active.is_none() && !required && j["enroll"] != true { return Ok(None) }
    let Purpose::Browser(_) = purpose else { return Ok(Some(Login::Challenge(J::Null))) };
    let key = crate::sso::key();
    let code = j["code"].as_str().unwrap_or("").trim();
    if code.is_empty() {
        if active.is_some() { return Ok(Some(Login::Challenge(json!({"challenge":true})))) }
        let mut bytes = [0;20];
        SystemRandom::new().fill(&mut bytes).map_err(|_| anyhow::anyhow!("No random source"))?;
        let seed = BASE32_NOPAD.encode(&bytes);
        let label: String = name.bytes().take(80).map(|b| format!("%{b:02X}")).collect();
        let uri = format!("otpauth://totp/Papillon:{label}?secret={seed}&issuer=Papillon");
        let svg = qrcode::QrCode::new(uri)?.render::<qrcode::render::svg::Color>().build();
        t.execute("update pp_user set otp_pending=$2,otp_until=now()+interval '10 minutes' where username=$1", &[&name,&auth::encrypt(&key,&seed)?])?;
        t.commit()?;
        return Ok(Some(Login::Challenge(json!({"challenge":true,"seed":seed,"qr":BASE64.encode(svg.as_bytes())}))))
    }
    if active.is_some() && code.len() == 24 {
        let digest = auth::sha(code);
        let Some(i) = codes.iter().position(|s| *s == digest) else { return Ok(Some(Login::Wrong)) };
        codes.swap_remove(i);
        t.execute("update pp_user set otp_codes=$2 where username=$1", &[&name,&json!(codes)])?;
    } else {
        let enrolling = active.is_none();
        let Some(enc) = active.or_else(|| r.get(4)) else { return Ok(Some(Login::Wrong)) };
        let bytes = BASE32_NOPAD.decode(auth::decrypt(&key,&enc)?.as_bytes())?;
        let now = chrono::Utc::now().timestamp()/30;
        let Some(step) = (now-1..=now+1).find(|&i| i > r.get::<_,i64>(2) && digits(&bytes,i) == code) else { return Ok(Some(Login::Wrong)) };
        if enrolling {
            *recovery = (0..8).map(|_| auth::token()[..24].to_string()).collect();
            codes = recovery.iter().map(|x| auth::sha(x)).collect();
            t.execute("delete from pp_session where username=$1", &[&name])?;
        }
        t.execute("update pp_user set otp=$2, otp_pending=null, otp_last=$3, otp_codes=$4 where username=$1", &[&name,&enc,&step,&json!(codes)])?;
    }
    t.commit()?;
    Ok(None)
}

#[test]
fn rfc6238_six_digits() {
    assert_eq!(digits(b"12345678901234567890", 59/30), "287082");
}
