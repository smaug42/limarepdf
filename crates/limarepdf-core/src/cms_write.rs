//! Making the CMS signature (RFC 5652 SignedData, detached) that goes into a PDF
//! signature's `/Contents`, as Acrobat writes it for `adbe.pkcs7.detached`: the signer's
//! certificate and the authorities above it, and signed attributes for the content type,
//! the signing time, the digest of the signed bytes and the signer's certificate (ESS
//! signing-certificate-v2, which stops another certificate for the same key being put in
//! its place), and a timestamp over the signature's value as an unsigned attribute when one
//! was asked for (`tsa.rs`). Written with the DER helpers in [`crate::asn1`].

use crate::asn1::{der, der_octets, der_oid, der_seq, der_set, der_uint, SEQUENCE};
use crate::cms_check::{oid, Cert, DigestAlg};
use crate::ids::UnlockedId;
use crate::Result;
use anyhow::{anyhow, bail};
use chrono::{DateTime, Datelike, Utc};
use der::asn1::ObjectIdentifier as Oid;
use der::Encode;

/// The SignedData for a PDF signature by `id` over `ranges` (the signed byte ranges), made
/// at `time`, without a timestamp.
pub(crate) fn signed_data(
    id: &UnlockedId,
    ranges: &[&[u8]],
    time: DateTime<Utc>,
) -> Result<Vec<u8>> {
    Ok(sign(id, ranges, time)?.finish(None))
}

/// A signature made, its SignedData still to be put together ([`Signed::finish`]), so that
/// a timestamp over its value can go in.
pub(crate) struct Signed {
    /// The signature's value, as the SignerInfo holds it.
    value: Vec<u8>,
    /// The SignerInfo's parts before its unsigned attributes, the value's included.
    signer_info: Vec<u8>,
    digest_alg: Vec<u8>,
    certs: Vec<u8>,
    /// The EncapsulatedContentInfo: only its type for a detached signature.
    content: Vec<u8>,
}

impl Signed {
    /// The signature's value: what a timestamp is asked for (RFC 3161, appendix A).
    pub(crate) fn value(&self) -> &[u8] {
        &self.value
    }

    /// The SignedData, with `token` (a timestamp token over the value) as the signer's
    /// unsigned attribute when given.
    pub(crate) fn finish(&self, token: Option<&[u8]>) -> Vec<u8> {
        let mut signer_info = self.signer_info.clone();
        if let Some(t) = token {
            let attr = der_seq(&[&der_oid(&oid::TIMESTAMP_TOKEN), &der_set(vec![t.to_vec()])]);
            signer_info.extend(der(0xa1, &attr));
        }
        // Version 3 when the content isn't plain data (RFC 5652 5.1).
        let detached = der_seq(&[&der_oid(&oid::DATA)]);
        let version = if self.content == detached { 1 } else { 3 };
        let sd = der_seq(&[
            &der_uint(version),
            &der_set(vec![self.digest_alg.clone()]),
            &self.content,
            &der(0xa0, &self.certs),
            &der_set(vec![der(SEQUENCE, &signer_info)]),
        ]);
        der(
            SEQUENCE,
            &[der_oid(&oid::SIGNED_DATA), der(0xa0, &sd)].concat(),
        )
    }
}

/// [`signed_data`]'s signature, its SignedData not yet put together.
pub(crate) fn sign(id: &UnlockedId, ranges: &[&[u8]], time: DateTime<Utc>) -> Result<Signed> {
    let detached = der_seq(&[&der_oid(&oid::DATA)]);
    signer(id, &oid::DATA, ranges, Some(time), detached)
}

/// A SignedData by `id` holding `content` of type `content_type`, as a timestamp
/// authority's token holds its TSTInfo: for the tests' stand-in authority
/// ([`crate::tsa::timestamp_seam`]).
#[cfg(any(test, feature = "test-seams"))]
pub(crate) fn encapsulated(id: &UnlockedId, content_type: &Oid, content: &[u8]) -> Result<Vec<u8>> {
    let info = der_seq(&[&der_oid(content_type), &der(0xa0, &der_octets(content))]);
    Ok(signer(id, content_type, &[content], None, info)?.finish(None))
}

/// A signature by `id` over `signed` (in pieces), whose content is of type `content_type`
/// and is written as `content` (an EncapsulatedContentInfo), with the signing time when
/// given.
fn signer(
    id: &UnlockedId,
    content_type: &Oid,
    signed: &[&[u8]],
    time: Option<DateTime<Utc>>,
    content: Vec<u8>,
) -> Result<Signed> {
    let digest = id.digest();
    let digest_alg = der_seq(&[&der_oid(&digest_oid(digest)?)]);
    let cert = Cert::parse(&id.cert.der)?;
    let tbs = cert.cert.tbs_certificate();
    let encode = |r: der::Result<Vec<u8>>| {
        r.map_err(|e| anyhow!("encoding the certificate's names failed: {e}"))
    };
    let issuer_serial = der_seq(&[
        &encode(tbs.issuer().to_der())?,
        &encode(tbs.serial_number().to_der())?,
    ]);

    let attr = |o: &Oid, value: Vec<u8>| der_seq(&[&der_oid(o), &der_set(vec![value])]);
    // ESSCertIDv2 with the default hash algorithm, SHA-256, left out as DER requires.
    let cert_id = der_seq(&[&der_octets(&DigestAlg::Sha256.hash(&[&id.cert.der]))]);
    let mut attrs = vec![
        attr(&oid::CONTENT_TYPE, der_oid(content_type)),
        attr(&oid::MESSAGE_DIGEST, der_octets(&digest.hash(signed))),
        attr(&oid::SIGNING_CERT_V2, der_seq(&[&der_seq(&[&cert_id])])),
    ];
    if let Some(t) = time {
        attrs.push(attr(&oid::SIGNING_TIME, asn1_time(t)));
    }
    let attrs = der_set(attrs);
    // The signature covers the attributes as a SET; in the SignerInfo they are [0].
    let value = id.sign(&attrs)?;
    let mut signed_attrs = attrs;
    signed_attrs[0] = 0xa0;

    let sig_alg = if id.is_rsa() {
        // As Acrobat writes it: rsaEncryption, with the digest named separately.
        der_seq(&[&der_oid(&oid::RSA), &[0x05, 0x00]])
    } else {
        let o = match digest {
            DigestAlg::Sha384 => oid::ECDSA_SHA384,
            _ => oid::ECDSA_SHA256,
        };
        der_seq(&[&der_oid(&o)])
    };
    let signer_info = [
        der_uint(1),
        issuer_serial,
        digest_alg.clone(),
        signed_attrs,
        sig_alg,
        der_octets(&value),
    ]
    .concat();
    let mut certs = id.cert.der.clone();
    for c in &id.chain {
        certs.extend_from_slice(&c.der);
    }
    Ok(Signed {
        value,
        signer_info,
        digest_alg,
        certs,
        content,
    })
}

fn digest_oid(d: DigestAlg) -> Result<Oid> {
    Ok(match d {
        DigestAlg::Sha256 => oid::SHA256,
        DigestAlg::Sha384 => oid::SHA384,
        DigestAlg::Sha512 => oid::SHA512,
        other => bail!("LimarePDF doesn't sign with {}", other.name()),
    })
}

/// A time as CMS writes it: UTCTime through 2049, GeneralizedTime after (RFC 5652 11.3).
fn asn1_time(t: DateTime<Utc>) -> Vec<u8> {
    if (1950..2050).contains(&t.year()) {
        der(0x17, t.format("%y%m%d%H%M%SZ").to_string().as_bytes())
    } else {
        der(0x18, t.format("%Y%m%d%H%M%SZ").to_string().as_bytes())
    }
}
