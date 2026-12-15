use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use time::Duration;

pub const SESSION_COOKIE: &str = "aether_session";

pub fn set_session_cookie(jar: CookieJar, raw_token: &str, secure: bool) -> CookieJar {
    let cookie = Cookie::build((SESSION_COOKIE, raw_token.to_string()))
        .http_only(true)
        .secure(secure)
        .path("/")
        .same_site(SameSite::Lax)
        // The server decides when a session ends (idle window plus absolute cap), so the
        // cookie lives as long as the longest a session can.
        .max_age(Duration::days(aether_orm::SESSION_MAX_DAYS))
        .build();
    jar.add(cookie)
}

pub fn clear_session_cookie(jar: CookieJar, secure: bool) -> CookieJar {
    let cookie = Cookie::build((SESSION_COOKIE, ""))
        .http_only(true)
        .secure(secure)
        .path("/")
        .same_site(SameSite::Lax)
        .max_age(Duration::seconds(0))
        .build();
    jar.add(cookie)
}

pub fn read_session_token(jar: &CookieJar) -> Option<String> {
    jar.get(SESSION_COOKIE)
        .map(|c| c.value().to_string())
        .filter(|v| !v.is_empty())
}

/// The sign-in challenge between the first factor and the second; sent only to the challenge endpoints.
pub const CHALLENGE_COOKIE: &str = "aether_mfa_challenge";
const CHALLENGE_PATH: &str = "/api/auth/mfa/challenge";

fn challenge_cookie(value: &str, secure: bool, max_age: Duration) -> Cookie<'static> {
    Cookie::build((CHALLENGE_COOKIE, value.to_string()))
        .http_only(true)
        .secure(secure)
        .path(CHALLENGE_PATH)
        // Lax: the cookie is set on a cross-site arrival (the identity provider's redirect) and must still be sent on
        // the navigation that follows to the challenge endpoints; its path keeps it off every other request.
        .same_site(SameSite::Lax)
        .max_age(max_age)
        .build()
}

pub fn set_challenge_cookie(jar: CookieJar, raw: &str, secure: bool) -> CookieJar {
    jar.add(challenge_cookie(raw, secure, Duration::minutes(aether_orm::CHALLENGE_MINUTES)))
}

pub fn clear_challenge_cookie(jar: CookieJar, secure: bool) -> CookieJar {
    jar.add(challenge_cookie("", secure, Duration::seconds(0)))
}

/// The browser a person chose not to be asked for a code on; sent only to the sign-in endpoints.
pub fn set_trusted_cookie(jar: CookieJar, raw: &str, secure: bool, days: i64) -> CookieJar {
    let cookie = Cookie::build((aether_core::access::trusted_devices::COOKIE, raw.to_string()))
        .http_only(true)
        .secure(secure)
        .path("/api/auth")
        // Lax: the identity provider's redirect back is a cross-site arrival and must still carry it.
        .same_site(SameSite::Lax)
        .max_age(Duration::days(days))
        .build();
    jar.add(cookie)
}

pub fn read_challenge_token(jar: &CookieJar) -> Option<String> {
    jar.get(CHALLENGE_COOKIE)
        .map(|c| c.value().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_challenge_cookie_reaches_only_the_challenge_endpoints() {
        let jar = set_challenge_cookie(CookieJar::new(), "raw", true);
        let cookie = jar.get(CHALLENGE_COOKIE).unwrap();
        assert_eq!(cookie.path(), Some("/api/auth/mfa/challenge"));
        assert_eq!(cookie.http_only(), Some(true));
        assert_eq!(cookie.secure(), Some(true));
        assert_eq!(cookie.same_site(), Some(SameSite::Lax));
        assert_eq!(cookie.max_age(), Some(Duration::minutes(5)));
        assert_eq!(read_challenge_token(&jar).as_deref(), Some("raw"));
        assert!(read_challenge_token(&clear_challenge_cookie(jar, true)).is_none());
    }
}
