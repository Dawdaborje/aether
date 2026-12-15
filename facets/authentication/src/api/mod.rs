mod login;
mod logout;
mod magic_link;
mod me;
mod methods;
mod mfa_challenge;
mod oauth;
mod orgs;
pub mod passkeys;

pub use login::login;
pub use logout::logout;
pub use magic_link::consume as consume_magic_link;
pub use me::{delete_avatar, get_avatar, get_member_avatar, me, patch_me, upload_avatar};
pub use methods::methods;
pub use mfa_challenge::{challenge as mfa_challenge, confirm as mfa_challenge_confirm, enroll as mfa_challenge_enroll, passkey_options as mfa_challenge_passkey_options, passkey_verify as mfa_challenge_passkey_verify, skip as mfa_challenge_skip, verify as mfa_challenge_verify};
pub use oauth::{oauth_callback, oauth_start};
pub use orgs::list_orgs;
pub mod scim;
