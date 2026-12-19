use aether_core::state::AppState;
use axum::{
    Router,
    routing::{delete, get, post},
};

use crate::{api, throttle};

pub fn routes(state: AppState) -> Router<AppState> {
    // Routes a stranger can hammer without a credential: each address gets a budget per minute.
    let sign_in = Router::new()
        .route("/login", post(api::login))
        .route("/magic-link/consume", post(api::consume_magic_link))
        .route("/oauth/{provider}/start", get(api::oauth_start))
        .route("/oauth/{provider}/callback", get(api::oauth_callback))
        // The second factor during sign-in: guessed codes count against the same per-address budget.
        .route("/mfa/challenge", get(api::mfa_challenge))
        .route("/mfa/challenge/verify", post(api::mfa_challenge_verify))
        .route("/mfa/challenge/enroll", post(api::mfa_challenge_enroll))
        .route("/mfa/challenge/confirm", post(api::mfa_challenge_confirm))
        .route("/mfa/challenge/skip", post(api::mfa_challenge_skip))
        .route("/mfa/challenge/passkey/options", post(api::mfa_challenge_passkey_options))
        .route("/mfa/challenge/passkey/verify", post(api::mfa_challenge_passkey_verify))
        .route("/sign-up", post(api::sign_up::start))
        .route("/sign-up/confirm", post(api::sign_up::confirm))
        .route("/passkey/options", post(api::passkeys::sign_in_options))
        .route("/passkey/sign-in", post(api::passkeys::sign_in))
        .route_layer(axum::middleware::from_fn_with_state(state, throttle::limit_sign_in));
    // The identity provider's calls: a bearer token, never a cookie.
    let scim = Router::new()
        .route("/ServiceProviderConfig", get(api::scim::service_provider))
        .route("/Users", get(api::scim::list).post(api::scim::create))
        .route("/Users/{id}", get(api::scim::get).put(api::scim::update).patch(api::scim::update).delete(api::scim::delete));
    Router::new()
        .merge(sign_in)
        .nest("/scim/{org}/v2", scim)
        .route("/mfa/passkeys", get(api::passkeys::list).post(api::passkeys::register))
        .route("/mfa/passkeys/options", post(api::passkeys::register_options))
        .route("/mfa/passkeys/remove", post(api::passkeys::remove))
        .route("/mfa/passkeys/assert-options", post(api::passkeys::assert_options))
        .route("/mfa/passkeys/step-up", post(api::passkeys::step_up))
        .route("/methods", get(api::methods))
        .route("/start", get(api::sign_up::choices))
        .route("/start/join", post(api::sign_up::join))
        .route("/sign-up/requests", get(api::sign_up::requests))
        .route("/sign-up/requests/{id}", post(api::sign_up::decide))
        .route("/invitations/{org}", get(api::sign_up::invitations).post(api::sign_up::invite))
        .route("/invitations/{org}/{id}", delete(api::sign_up::revoke_invitation))
        .route("/me/delete", post(api::sign_up::delete_me))
        .route("/logout", post(api::logout))
        .route("/me", get(api::me).patch(api::patch_me))
        .route(
            "/me/avatar",
            get(api::get_avatar)
                .post(api::upload_avatar)
                .delete(api::delete_avatar),
        )
        .route("/users/{key}/avatar", get(api::get_member_avatar))
        .route("/orgs", get(api::list_orgs))
}
