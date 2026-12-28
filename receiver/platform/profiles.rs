//! Bluetooth service identifiers as serialized by SDP. Profile selectors in
//! this API are identifiers only. The vendor stack allocates the actual channel.
pub const AA: u8 = 8;
pub const IAP: u8 = 3;
pub const CP: u8 = 4;
pub const AA_ID: [u8; 16] = 0x4de17a0052cb11e6bdf40800200c9a66u128.to_be_bytes();
pub const IAP_ID: [u8; 16] = 0x00000000decafadedecadeafdecacaffu128.to_be_bytes();
pub const CP_ID: [u8; 16] = 0xec884348cd4140a29727575d50bf1fd3u128.to_be_bytes();
pub const CLIENT_ID: [u8; 16] = 0x00000000decafadedecadeafdecacafeu128.to_be_bytes();
pub const PATH: &[u8] = b"/var/run/avh-rcv/spp\0";
pub const HEADER: [u8; 4] = *b"APS1";
pub const TRUSTED: u8 = 7;
pub fn profile(id: u8) -> Option<(&'static [u8; 16], &'static [u8])> {
    match id {
        AA => Some((&AA_ID, b"Android Auto Wireless")),
        IAP => Some((&IAP_ID, b"Wireless iAP")),
        CP => Some((&CP_ID, b"CarPlay")),
        _ => None,
    }
}
