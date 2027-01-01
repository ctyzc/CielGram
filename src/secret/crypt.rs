//! Шифрование секретных чатов: общий ключ по Диффи — Хеллману и упаковка сообщений (MTProto 2.0).

use std::sync::atomic::{AtomicI32, Ordering};

use grammers_crypto::aes::{ige_decrypt, ige_encrypt};
use num_bigint::BigUint;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::lang::tr;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("system random");
    b
}

/// Простое число и основание, с которыми Telegram предлагает договариваться о ключах.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    pub g: i32,
    pub p: Vec<u8>,
    pub version: i32,
}

impl Group {
    /// Плохое простое число дало бы серверу прочитать переписку. Проверка долгая, поэтому одна на версию.
    pub fn check(&self) -> anyhow::Result<()> {
        static GOOD: AtomicI32 = AtomicI32::new(0);
        if self.version != 0 && GOOD.load(Ordering::Relaxed) == self.version {
            return Ok(());
        }
        let good = grammers_crypto::check_dh_prime(&BigUint::from_bytes_be(&self.p), self.g).unwrap_or(false);
        anyhow::ensure!(good, tr("сервер прислал негодные параметры шифрования", "the server sent bad encryption parameters"));
        GOOD.store(self.version, Ordering::Relaxed);
        Ok(())
    }

    /// Чужое число не должно быть ни слишком малым, ни слишком большим: иначе ключ можно угадать.
    fn accept(&self, theirs: &[u8]) -> anyhow::Result<BigUint> {
        let (n, p) = (BigUint::from_bytes_be(theirs), BigUint::from_bytes_be(&self.p));
        let edge = BigUint::from(1u8) << (2048 - 64);
        anyhow::ensure!(p > edge && n >= edge && n <= &p - &edge, tr("ключ собеседника не прошёл проверку", "the other side's key failed the check"));
        Ok(n)
    }

    /// Своя половина: тайное число и то, что отправляют собеседнику. `salt` — случайность от сервера.
    pub fn half(&self, salt: &[u8]) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
        loop {
            let mut a = random::<256>();
            a.iter_mut().zip(salt).for_each(|(a, s)| *a ^= s);
            let shown = BigUint::from(self.g as u32).modpow(&BigUint::from_bytes_be(&a), &BigUint::from_bytes_be(&self.p));
            let shown = long(&shown);
            if self.accept(&shown).is_ok() {
                return Ok((a.to_vec(), shown));
            }
            anyhow::ensure!(self.p.len() == 256, "bad p");
        }
    }

    pub fn key(&self, secret: &[u8], theirs: &[u8]) -> anyhow::Result<Key> {
        let theirs = self.accept(theirs)?;
        Ok(Key(long(&theirs.modpow(&BigUint::from_bytes_be(secret), &BigUint::from_bytes_be(&self.p)))))
    }
}

fn long(n: &BigUint) -> Vec<u8> {
    let bytes = n.to_bytes_be();
    let mut out = vec![0; 256usize.saturating_sub(bytes.len())];
    out.extend(bytes);
    out
}

/// Общий ключ, 256 байт.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Key(Vec<u8>);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Key {
    pub fn print(&self) -> i64 {
        let hash = Sha1::digest(&self.0);
        i64::from_le_bytes(hash[12..20].try_into().expect("8 bytes"))
    }

    /// Из этого рисуется картинка ключа, одинаковая у обоих.
    pub fn picture(&self) -> Vec<u8> {
        let mut out = Sha1::digest(&self.0)[..16].to_vec();
        out.extend(&Sha256::digest(&self.0)[..20]);
        out
    }

    fn cipher(&self, msg_key: &[u8], x: usize) -> ([u8; 32], [u8; 32]) {
        let a = Sha256::new().chain_update(msg_key).chain_update(&self.0[x..x + 36]).finalize();
        let b = Sha256::new().chain_update(&self.0[40 + x..76 + x]).chain_update(msg_key).finalize();
        let (mut key, mut iv) = ([0; 32], [0; 32]);
        for (i, (k, v)) in key.iter_mut().zip(&mut iv).enumerate() {
            (*k, *v) = if (8..24).contains(&i) { (b[i], a[i]) } else { (a[i], b[i]) };
        }
        (key, iv)
    }

    fn msg_key(&self, plain: &[u8], x: usize) -> [u8; 16] {
        let hash = Sha256::new().chain_update(&self.0[88 + x..120 + x]).chain_update(plain).finalize();
        hash[8..24].try_into().expect("16 bytes")
    }

    /// `creator` — чат начали мы: две стороны шифруют разными частями ключа.
    pub fn seal(&self, body: &[u8], creator: bool) -> Vec<u8> {
        let x = if creator { 0 } else { 8 };
        let mut plain = (body.len() as u32).to_le_bytes().to_vec();
        plain.extend(body);
        // От 12 байт, до кратного 16; лишние блоки скрывают длину текста.
        let extra = usize::from(random::<1>()[0] % 16) * 16;
        let padding = 12 + (16 - (plain.len() + 12) % 16) % 16 + extra;
        let mut noise = vec![0; padding];
        getrandom::fill(&mut noise).expect("system random");
        plain.extend(noise);
        let msg_key = self.msg_key(&plain, x);
        let (key, iv) = self.cipher(&msg_key, x);
        ige_encrypt(&mut plain, &key, &iv);
        let mut out = self.print().to_le_bytes().to_vec();
        out.extend(msg_key);
        out.extend(plain);
        out
    }

    pub fn open(&self, packet: &[u8], creator: bool) -> anyhow::Result<Vec<u8>> {
        let x = if creator { 8 } else { 0 };
        anyhow::ensure!(packet.len() >= 24 + 16 && (packet.len() - 24).is_multiple_of(16), "bad length");
        anyhow::ensure!(packet[..8] == self.print().to_le_bytes(), "another key");
        let msg_key = &packet[8..24];
        let (key, iv) = self.cipher(msg_key, x);
        let mut plain = packet[24..].to_vec();
        ige_decrypt(&mut plain, &key, &iv);
        anyhow::ensure!(self.msg_key(&plain, x) == msg_key, "bad message key");
        let len = u32::from_le_bytes(plain[..4].try_into()?) as usize;
        let padding = (plain.len() - 4).checked_sub(len);
        anyhow::ensure!(padding.is_some_and(|p| (12..=1024).contains(&p)) && len.is_multiple_of(4), "bad padding");
        plain.drain(..4);
        plain.truncate(len);
        Ok(plain)
    }
}

/// Ключ, которым зашифрован сам файл.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileKey {
    pub key: [u8; 32],
    pub iv: [u8; 32],
}

impl std::fmt::Debug for FileKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileKey(..)")
    }
}

impl FileKey {
    pub fn fresh() -> Self {
        Self { key: random(), iv: random() }
    }

    pub fn from(key: &[u8], iv: &[u8]) -> anyhow::Result<Self> {
        Ok(Self { key: key.try_into()?, iv: iv.try_into()? })
    }

    /// По этому числу сверяют, что файл и ключ — от одного сообщения.
    pub fn print(&self) -> i32 {
        let hash = md5::Md5::new().chain_update(self.key).chain_update(self.iv).finalize();
        let word = |at: usize| i32::from_le_bytes([hash[at], hash[at + 1], hash[at + 2], hash[at + 3]]);
        word(0) ^ word(4)
    }

    pub fn seal(&self, data: &mut Vec<u8>) {
        let tail = data.len().next_multiple_of(16) - data.len();
        data.extend(&random::<16>()[..tail]);
        ige_encrypt(data, &self.key, &self.iv);
    }

    /// `size` — сколько в файле настоящих байт: дальше добивка.
    pub fn open(&self, data: &mut Vec<u8>, size: usize) -> anyhow::Result<()> {
        anyhow::ensure!(data.len().is_multiple_of(16) && data.len() >= size, "bad file length");
        ige_decrypt(data, &self.key, &self.iv);
        data.truncate(size);
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Простое число, которое раздаёт сам Telegram.
    pub fn group() -> Group {
        let p = "C71CAEB9C6B1C9048E6C522F70F13F73980D40238E3E21C14934D037563D930F48198A0AA7C14058229493D22530F4DBFA336F6E0AC925139543AED44CCE7C3720FD51F69458705AC68CD4FE6B6B13ABDC9746512969328454F18FAF8C595F642477FE96BB2A941D5BCD1D4AC8CC49880708FA9B378E3C4F3A9060BEE67CF9A4A4A695811051907E162753B56B0F6B410DBA74D8A84B2A14B3144E0EF1284754FD17ED950D5965B4B9DD46582DB1178D169C6BC465B0D6FF9CA3928FEF5B9AE4E418FC15E83EBEA0F87FA9FF5EED70050DED2849F47BF959D956850CE929851F0D8115F635B105EE2E4E15D04B2454BF6F4FADF034B10403119CD8E3B92FCC5B";
        Group { g: 3, p: grammers_crypto::hex::from_hex(p), version: 3 }
    }

    pub fn pair() -> (Key, Key) {
        let group = group();
        let (a, g_a) = group.half(&[]).unwrap();
        let (b, g_b) = group.half(&[7; 256]).unwrap();
        (group.key(&a, &g_b).unwrap(), group.key(&b, &g_a).unwrap())
    }

    #[test]
    fn both_sides_get_one_key() {
        let (ours, theirs) = pair();
        assert_eq!(ours, theirs);
        assert_eq!((ours.print(), ours.picture().len()), (theirs.print(), 36));
    }

    #[test]
    fn weak_numbers_are_refused() {
        let group = group();
        let (a, _) = group.half(&[]).unwrap();
        let mut last = group.p.clone();
        *last.last_mut().unwrap() -= 1;
        for bad in [vec![], vec![0], vec![1], vec![2; 100], last, group.p.clone(), vec![0xff; 256]] {
            assert!(group.key(&a, &bad).is_err());
        }
        assert!(Group { p: vec![0xff; 256], version: 0, ..group.clone() }.check().is_err());
        assert!(Group { g: 2, version: 0, ..group }.check().is_err());
    }

    #[test]
    fn a_sealed_message_opens_only_on_the_other_side() {
        let (key, _) = pair();
        for len in [0, 4, 12, 16, 400] {
            let body = vec![9; len];
            let packet = key.seal(&body, true);
            assert_eq!(key.open(&packet, false).unwrap(), body);
            assert!(key.open(&packet, true).is_err());
            for at in [0, 10, 30, packet.len() - 1] {
                let mut broken = packet.clone();
                broken[at] ^= 1;
                assert!(key.open(&broken, false).is_err());
            }
            assert!(key.open(&packet[..packet.len() - 16], false).is_err());
        }
        assert!(key.open(&[], false).is_err());
    }

    #[test]
    fn files_come_back_whole() {
        let key = FileKey::fresh();
        for len in [0usize, 1, 16, 1000] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let mut data = plain.clone();
            key.seal(&mut data);
            assert!(data.len().is_multiple_of(16) && (len < 16 || data[..16] != plain[..16]));
            key.open(&mut data, len).unwrap();
            assert_eq!(data, plain);
        }
        assert!(key.open(&mut vec![0; 15], 15).is_err());
        assert_ne!(key.print(), FileKey::fresh().print());
    }
}
