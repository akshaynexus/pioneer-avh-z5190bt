//! Encode two forms of Wi-Fi settings for an in-memory compatibility test.
//! These are application messages, not a paired Bluetooth link, an iAP2
//! authentication session, an Apple accessory identity or a projection engine.
use super::Result;
use livi_setup_codecs::{
    messages::wifi::{AccessoryWiFiConfigurationInformation as Info, SecurityType},
    proto, wpp, CsmMessage,
};
pub const SSID: &str = "AVH-Lab";
pub const AP_IP: &str = "192.168.50.1";
pub const CHANNEL: u8 = 36;
pub const FREQ: u32 = 5180;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Client {
    Android,
    Apple,
}
impl Client {
    pub fn name(self) -> &'static str {
        match self {
            Self::Android => "Android-WPP",
            Self::Apple => "Apple-iAP2",
        }
    }
    pub fn phy(self) -> u32 {
        match self {
            Self::Android => 1,
            Self::Apple => 2,
        }
    }
    pub fn port(self) -> u16 {
        // Lab-only endpoints. Neither serves media.
        match self {
            Self::Android => avh_receiver::android::PORT,
            Self::Apple => 7000,
        }
    }
    pub fn encode(self, secret: &str, bssid: &str) -> Result<Vec<u8>> {
        check_secret(secret)?;
        let msg = match self {
            Self::Android => {
                let mut messages = wpp::wifi_version_request(CHANNEL.into());
                messages.extend(wpp::wifi_start_request(AP_IP, self.port()));
                messages.extend(wpp::wifi_info_response(SSID, secret, bssid));
                messages
            }
            Self::Apple => Info {
                ssid: Some(SSID.into()),
                passphrase: Some(secret.into()),
                security_type: SecurityType::WpaWpa2,
                channel: CHANNEL,
            }
            .encode(),
        };
        Ok(msg)
    }
    pub fn decode(self, data: &[u8]) -> Result<Join> {
        // Test inputs come only from the other end of the private guest pipe.
        if data.len() > 1024 {
            return Err("Unexpected settings length".into());
        }
        let (ssid, key) = match self {
            Self::Apple => {
                let info = Info::decode(data)?;
                if info.encode() != data
                    || info.security_type != SecurityType::WpaWpa2
                    || info.channel != CHANNEL
                {
                    return Err("Wrong iAP2 Wi-Fi parameters".into());
                }
                (
                    info.ssid.ok_or("Missing SSID")?,
                    info.passphrase.ok_or("Missing passphrase")?,
                )
            }
            Self::Android => {
                let mut reader = wpp::FrameReader::default();
                for chunk in data.chunks(3) {
                    reader.push(chunk)
                }
                let (msg, version) = reader.next_frame().ok_or("Missing WPP version")?;
                if msg != wpp::MSG_WIFI_VERSION_REQUEST
                    || proto::varint_field(&version, 1) != Some(6)
                {
                    return Err("WPP version mismatch".into());
                }
                // The VM uses channel 36. Keep recorded 8.11 lab handoffs
                // readable while validating both complete envelopes below.
                let legacy = version == [8, 6, 16, 0, 34, 2, 188, 40];
                if !legacy && proto::varint_field(&version, 4) != Some(FREQ.into()) {
                    return Err("Unexpected WPP band".into());
                }
                let (msg, start) = reader.next_frame().ok_or("Missing WPP endpoint")?;
                if msg != wpp::MSG_WIFI_START_REQUEST
                    || bytes_field(&start, 1)? != AP_IP.as_bytes()
                    || proto::varint_field(&start, 2) != Some(self.port().into())
                {
                    return Err("Unexpected WPP endpoint".into());
                }
                let (msg, reply) = reader.next_frame().ok_or("Missing WPP access point")?;
                if msg != wpp::MSG_WIFI_INFO_RESPONSE
                    || proto::varint_field(&reply, 4) != Some(8)
                    || proto::varint_field(&reply, 5) != Some(0)
                {
                    return Err("Expected WPA2 settings".into());
                }
                let key = std::str::from_utf8(bytes_field(&reply, 2)?)?;
                let bssid = std::str::from_utf8(bytes_field(&reply, 3)?)?;
                let mut expected = self.encode(key, bssid)?;
                if legacy {
                    let new_len = wpp::wifi_version_request(CHANNEL.into()).len();
                    expected.splice(
                        ..new_len,
                        wpp::frame(wpp::MSG_WIFI_VERSION_REQUEST, &version),
                    );
                }
                if bssid.len() != 17 || expected != data {
                    return Err("Invalid WPP envelope".into());
                }
                (
                    String::from_utf8(bytes_field(&reply, 1)?.to_vec())?,
                    key.to_owned(),
                )
            }
        };
        if ssid != SSID {
            return Err("Wrong lab SSID".into());
        }
        check_secret(&key)?;
        Ok(Join { ssid, key })
    }
}
pub struct Join {
    pub ssid: String,
    pub key: String,
}
fn check_secret(s: &str) -> Result<()> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid temporary test key".into());
    }
    Ok(())
}
fn bytes_field(buf: &[u8], field: u64) -> Result<&[u8]> {
    let mut i = 0;
    while i < buf.len() {
        let tag = proto::read_varint(buf, &mut i).ok_or("Invalid field")?;
        let n = proto::read_varint(buf, &mut i).ok_or("Missing value")?;
        match tag & 7 {
            0 => continue,
            2 => {
                let end = i.checked_add(usize::try_from(n)?).ok_or("Field overflow")?;
                let data = buf.get(i..end).ok_or("Field exceeds message")?;
                if tag >> 3 == field {
                    return Ok(data);
                }
                i = end;
            }
            _ => return Err("Unexpected test message type".into()),
        }
    }
    Err("Missing test field".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_frequency_framing() {
        let mut wire = Client::Android
            .encode(&"ab".repeat(16), "02:00:00:00:00:01")
            .unwrap();
        assert_eq!(&wire[..11], &[0, 7, 0, 4, 8, 6, 16, 0, 32, 188, 40]);
        wire[1] = 8;
        wire.splice(8..9, [34, 2]);
        assert!(Client::Android.decode(&wire).is_ok());
        wire[10] = 189;
        assert!(Client::Android.decode(&wire).is_err());
    }
    #[test]
    fn roundtrip() {
        let temporary = "cafe".repeat(8);
        for mode in [Client::Android, Client::Apple] {
            let msg = mode.encode(&temporary, "02:00:00:00:00:01").unwrap();
            let joined = mode.decode(&msg).unwrap();
            assert_eq!(joined.key, temporary);
            assert_eq!(joined.ssid, SSID);
            for i in 0..msg.len() {
                assert!(mode.decode(&msg[..i]).is_err())
            }
            let mut extra = msg;
            extra.push(0);
            assert!(mode.decode(&extra).is_err());
            assert!(mode.encode("bad", "").is_err());
        }
    }
}
