//! PKCS#12 certificate import for TAK profiles.

use cbc::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit, block_padding::Pkcs7};
use cms::content_info::ContentInfo;
use cms::encrypted_data::EncryptedData;
use der::asn1::{ContextSpecific, ObjectIdentifier, OctetString};
use der::{Decode, Encode, Reader, SliceReader};
use hmac_legacy::digest::core_api::BlockSizeUser;
use hmac_legacy::digest::{Digest, FixedOutputReset};
use hmac_legacy::{Mac, SimpleHmac};
use pkcs12::cert_type::CertBag;
use pkcs12::kdf::{Pkcs12KeyType, derive_key_utf8};
use pkcs12::mac_data::MacData;
use pkcs12::pbe_params::EncryptedPrivateKeyInfo;
use pkcs12::pfx::Pfx;
use pkcs12::safe_bag::{SafeBag, SafeContents};
use x509_cert::Certificate;
use x509_cert::spki::AlgorithmIdentifierOwned;

const DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.1");
const ENCRYPTED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.6");
const LOCAL_KEY_ID: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.21");
const X509_CERTIFICATE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.22.1");
const COMMON_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");
const PBES2: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.5.13");
const SHA1: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.14.3.2.26");
const SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
const SHA384: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.2");
const SHA512: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.3");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct P12Cert {
    pub(crate) pem: String,
    pub(crate) common_name: Option<String>,
    pub(crate) key_id: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct P12Key {
    pub(crate) pem: String,
    pub(crate) key_id: Option<Vec<u8>>,
}

impl std::fmt::Debug for P12Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("P12Key")
            .field("key_id", &self.key_id)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct P12 {
    pub(crate) certs: Vec<P12Cert>,
    pub(crate) keys: Vec<P12Key>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum P12Error {
    Password,
    Malformed(String),
}

impl From<der::Error> for P12Error {
    fn from(err: der::Error) -> Self {
        Self::Malformed(err.to_string())
    }
}

impl P12 {
    pub(crate) fn open_with_any(data: &[u8], passwords: &[String]) -> Result<Self, P12Error> {
        let mut last = P12Error::Password;
        for password in passwords {
            match Self::open(data, password) {
                Ok(p12) => return Ok(p12),
                Err(P12Error::Password) => {}
                Err(err) => last = err,
            }
        }
        Err(last)
    }

    pub(crate) fn open(data: &[u8], password: &str) -> Result<Self, P12Error> {
        let pfx = Pfx::from_der(data)?;
        if pfx.auth_safe.content_type != DATA {
            return Err(P12Error::Malformed("auth safe is not plain data".into()));
        }
        let auth_safe = OctetString::from_der(&pfx.auth_safe.content.to_der()?)?;
        let auth_safe = auth_safe.as_bytes();

        let verified_by_mac = match &pfx.mac_data {
            Some(mac_data) => {
                Self::verify_mac(mac_data, password, auth_safe)?;
                true
            }
            None => false,
        };

        let attempt = || -> Result<Self, P12Error> {
            let mut p12 = Self::default();
            for content in Vec::<ContentInfo>::from_der(auth_safe)? {
                let bags = match content.content_type {
                    DATA => OctetString::from_der(&content.content.to_der()?)?.into_bytes(),
                    ENCRYPTED_DATA => {
                        let encrypted = EncryptedData::from_der(&content.content.to_der()?)?;
                        let info = encrypted.enc_content_info;
                        match info.encrypted_content {
                            Some(ciphertext) => Self::decrypt(
                                &info.content_enc_alg,
                                ciphertext.as_bytes(),
                                password,
                            )?,
                            None => continue,
                        }
                    }
                    _ => continue,
                };
                p12.read_bags(&SafeContents::from_der(&bags)?, password)?;
            }
            Ok(p12)
        };

        match attempt() {
            Err(P12Error::Malformed(_)) if !verified_by_mac => Err(P12Error::Password),
            other => other,
        }
    }

    fn read_bags(&mut self, bags: &[SafeBag], password: &str) -> Result<(), P12Error> {
        for bag in bags {
            let key_id = Self::attribute(bag, LOCAL_KEY_ID)
                .and_then(|der| OctetString::from_der(&der).ok())
                .map(|id| id.into_bytes());

            match bag.bag_id {
                pkcs12::PKCS_12_CERT_BAG_OID => {
                    let bag: ContextSpecific<CertBag> = ContextSpecific::from_der(&bag.bag_value)?;
                    if bag.value.cert_id != X509_CERTIFICATE {
                        continue;
                    }
                    let der = bag.value.cert_value.as_bytes();
                    let common_name = Certificate::from_der(der)
                        .ok()
                        .and_then(|cert| Self::common_name(&cert));
                    self.certs.push(P12Cert {
                        pem: Self::to_pem("CERTIFICATE", der),
                        common_name,
                        key_id,
                    });
                }
                pkcs12::PKCS_12_PKCS8_KEY_BAG_OID => {
                    let bag: ContextSpecific<EncryptedPrivateKeyInfo> =
                        ContextSpecific::from_der(&bag.bag_value)?;
                    let plain = Self::decrypt(
                        &bag.value.encryption_algorithm,
                        bag.value.encrypted_data.as_bytes(),
                        password,
                    )?;
                    pkcs12::safe_bag::PrivateKeyInfo::from_der(&plain)?;
                    self.keys.push(P12Key {
                        pem: Self::to_pem("PRIVATE KEY", &plain),
                        key_id,
                    });
                }
                pkcs12::PKCS_12_KEY_BAG_OID => {
                    let any = der::Any::from_der(&bag.bag_value)?;
                    let plain = any.value().to_vec();
                    pkcs12::safe_bag::PrivateKeyInfo::from_der(&plain)?;
                    self.keys.push(P12Key {
                        pem: Self::to_pem("PRIVATE KEY", &plain),
                        key_id,
                    });
                }
                pkcs12::PKCS_12_SAFE_CONTENTS_BAG_OID => {
                    let any = der::Any::from_der(&bag.bag_value)?;
                    self.read_bags(&SafeContents::from_der(any.value())?, password)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn attribute(bag: &SafeBag, oid: ObjectIdentifier) -> Option<Vec<u8>> {
        bag.bag_attributes
            .as_ref()?
            .iter()
            .find(|attribute| attribute.oid == oid)?
            .values
            .iter()
            .next()?
            .to_der()
            .ok()
    }

    fn common_name(cert: &Certificate) -> Option<String> {
        cert.tbs_certificate
            .subject
            .0
            .iter()
            .flat_map(|rdn| rdn.0.iter())
            .find(|atv| atv.oid == COMMON_NAME)
            .and_then(|atv| {
                atv.value.decode_as::<String>().ok().or_else(|| {
                    std::str::from_utf8(atv.value.value())
                        .ok()
                        .map(str::to_string)
                })
            })
    }

    fn to_pem(tag: &str, der: &[u8]) -> String {
        pem::encode_config(
            &pem::Pem::new(tag, der.to_vec()),
            pem::EncodeConfig::new().set_line_ending(pem::LineEnding::LF),
        )
        .trim()
        .to_string()
    }

    fn verify_mac(mac_data: &MacData, password: &str, data: &[u8]) -> Result<(), P12Error> {
        match mac_data.mac.algorithm.oid {
            SHA1 => Self::check_mac::<sha1_legacy::Sha1>(mac_data, password, data),
            SHA256 => Self::check_mac::<sha2_legacy::Sha256>(mac_data, password, data),
            SHA384 => Self::check_mac::<sha2_legacy::Sha384>(mac_data, password, data),
            SHA512 => Self::check_mac::<sha2_legacy::Sha512>(mac_data, password, data),
            other => Err(P12Error::Malformed(format!(
                "unsupported MAC algorithm {}",
                other
            ))),
        }
    }

    fn check_mac<D>(mac_data: &MacData, password: &str, data: &[u8]) -> Result<(), P12Error>
    where
        D: Digest + FixedOutputReset + BlockSizeUser + Clone,
    {
        let key = derive_key_utf8::<D>(
            password,
            mac_data.mac_salt.as_bytes(),
            Pkcs12KeyType::Mac,
            mac_data.iterations,
            <D as Digest>::output_size(),
        )?;
        let mut mac = SimpleHmac::<D>::new_from_slice(&key)
            .map_err(|err| P12Error::Malformed(err.to_string()))?;
        mac.update(data);
        mac.verify_slice(mac_data.mac.digest.as_bytes())
            .map_err(|_| P12Error::Password)
    }

    fn decrypt(
        algorithm: &AlgorithmIdentifierOwned,
        data: &[u8],
        password: &str,
    ) -> Result<Vec<u8>, P12Error> {
        let parameters = algorithm
            .parameters
            .as_ref()
            .ok_or_else(|| P12Error::Malformed("encryption has no parameters".into()))?
            .to_der()?;

        match algorithm.oid {
            PBES2 => {
                let parameters = <pkcs5::pbes2::Parameters as der08::Decode>::from_der(&parameters)
                    .map_err(|error| P12Error::Malformed(error.to_string()))?;
                parameters
                    .decrypt(password.as_bytes(), data)
                    .map_err(|_| P12Error::Password)
            }
            pkcs12::PKCS_12_PBE_WITH_SHAAND3_KEY_TRIPLE_DES_CBC => {
                Self::legacy::<des::TdesEde3>(&parameters, data, password, 24)
            }
            pkcs12::PKCS_12_PBEWITH_SHAAND40_BIT_RC2_CBC => {
                Self::legacy::<rc2::Rc2>(&parameters, data, password, 5)
            }
            pkcs12::PKCS_12_PBE_WITH_SHAAND128_BIT_RC2_CBC => {
                Self::legacy::<rc2::Rc2>(&parameters, data, password, 16)
            }
            other => Err(P12Error::Malformed(format!(
                "unsupported encryption {}",
                other
            ))),
        }
    }

    fn legacy<C>(
        parameters: &[u8],
        data: &[u8],
        password: &str,
        key_len: usize,
    ) -> Result<Vec<u8>, P12Error>
    where
        C: BlockCipherDecrypt + KeyInit,
    {
        let mut reader = SliceReader::new(parameters)?;
        let (salt, iterations) = reader.sequence(|reader| {
            let salt = OctetString::decode(reader)?;
            let iterations: i32 = reader.decode()?;
            Ok((salt, iterations))
        })?;

        let key = derive_key_utf8::<sha1_legacy::Sha1>(
            password,
            salt.as_bytes(),
            Pkcs12KeyType::EncryptionKey,
            iterations,
            key_len,
        )?;
        let iv = derive_key_utf8::<sha1_legacy::Sha1>(
            password,
            salt.as_bytes(),
            Pkcs12KeyType::Iv,
            iterations,
            8,
        )?;

        let cipher = cbc::Decryptor::<C>::new_from_slices(&key, &iv)
            .map_err(|err| P12Error::Malformed(err.to_string()))?;
        cipher
            .decrypt_padded_vec::<Pkcs7>(data)
            .map_err(|_| P12Error::Password)
    }
}
