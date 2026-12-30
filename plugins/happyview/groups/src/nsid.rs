//! Every Atmosphere Groups and Spaces name this plugin uses.

use alloc::format;
use alloc::string::String;

pub const MEMBERS_SPACE: &str = "org.atgrp.members";
pub const META_SPACE: &str = "org.atgrp.meta";
pub const INBOX_SPACE: &str = "org.atgrp.inbox";
pub const SELF_KEY: &str = "self";

pub const DECLARATION: &str = "org.atgrp.declaration";
pub const ABOUT: &str = "org.atgrp.about";
pub const CONFIG: &str = "org.atgrp.config";
pub const MEMBERSHIP: &str = "org.atgrp.membership";
pub const ROLE: &str = "org.atgrp.role";
pub const CONFIRMATION: &str = "org.atgrp.confirmation";
pub const INVITE: &str = "org.atgrp.invite";

pub const REQUEST_JOIN: &str = "org.atgrp.requestJoin";
pub const LEAVE_GROUP: &str = "org.atgrp.leaveGroup";
/// The service id a group host serves the group methods under.
pub const HOST_SERVICE: &str = "atgrp";

/// `at:space/<authority>/<type>/self`
pub fn space_uri(authority: &str, space_type: &str) -> String {
    format!("at:space/{authority}/{space_type}/{SELF_KEY}")
}

/// The authority DID of a space URI in any form a PDS has listed one in:
/// `at:space/<did>/…`, `at://<did>/space/…` or `ats://<did>/…`.
pub fn space_authority(uri: &str) -> Option<&str> {
    let did = if let Some(rest) = uri.strip_prefix("at:space/") {
        rest.split('/').next()
    } else if let Some(rest) = uri.strip_prefix("at://") {
        let mut parts = rest.split('/');
        let did = parts.next();
        (parts.next() == Some("space")).then_some(did).flatten()
    } else if let Some(rest) = uri.strip_prefix("ats://") {
        rest.split('/').next()
    } else {
        None
    }?;
    did.starts_with("did:").then_some(did)
}

/// The type NSID of a space URI in any of those forms.
pub fn space_type(uri: &str) -> Option<&str> {
    if let Some(rest) = uri.strip_prefix("at:space/") {
        rest.split('/').nth(1)
    } else if let Some(rest) = uri.strip_prefix("at://") {
        rest.split('/').nth(2)
    } else if let Some(rest) = uri.strip_prefix("ats://") {
        rest.split('/').nth(1)
    } else {
        None
    }
}

/// A membership's record key: its member's DID, except that a `did:web`'s
/// encoded port is written unencoded, since a record key can't hold `%`.
pub fn membership_key(member: &str) -> String {
    match member.strip_prefix("did:web:") {
        Some(rest) => format!("did:web:{}", rest.replace("%3A", ":")),
        None => member.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_space_uri_names_its_authority_in_every_form() {
        for uri in [
            "at:space/did:plc:g/org.atgrp.members/self",
            "at://did:plc:g/space/org.atgrp.members/self",
            "ats://did:plc:g/org.atgrp.members/self",
        ] {
            assert_eq!(space_authority(uri), Some("did:plc:g"), "{uri}");
            assert_eq!(space_type(uri), Some(MEMBERS_SPACE), "{uri}");
        }
        assert_eq!(space_authority("at://did:plc:g/app.bsky.feed.post/1"), None);
        assert_eq!(space_authority("at:space/handle.example/x/self"), None);
    }

    #[test]
    fn a_membership_key_leaves_a_did_web_port_unencoded() {
        assert_eq!(membership_key("did:plc:abc"), "did:plc:abc");
        assert_eq!(
            membership_key("did:web:localhost%3A2583"),
            "did:web:localhost:2583"
        );
        assert_eq!(membership_key("did:web:example.com"), "did:web:example.com");
    }
}
