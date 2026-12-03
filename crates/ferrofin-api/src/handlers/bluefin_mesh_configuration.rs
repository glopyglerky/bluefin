//! Optional legacy credentials and the native mesh routing origin.
//! The internal origin scopes protected paths; it is never a network target.
use super::*;

pub(super) struct Configuration {
    pub(super) webauthn: Option<Webauthn>,
    pub(super) native_passkeys: Option<native::Profile>,
    pub(super) rp_id: String,
    pub(super) origin: String,
    pub(super) browser_page: Option<Url>,
    pub(super) web_launch: Option<WebLaunchBase>,
}

struct WebIdentity {
    webauthn: Webauthn,
    rp_id: String,
    origin: String,
    browser_page: Url,
}

pub(super) fn unavailable() -> ApiError {
    ApiError::ServiceUnavailable(
        "Legacy platform credentials are unavailable. Use a Bluefin Connect code.".into(),
    )
}

fn web_identity(published_url: &str) -> Result<WebIdentity, ApiError> {
    let origin_url = Url::parse(published_url).map_err(|_| failed())?;
    if origin_url.scheme() != "https"
        || !origin_url.username().is_empty()
        || origin_url.password().is_some()
        || origin_url.query().is_some()
        || origin_url.fragment().is_some()
    {
        return Err(failed());
    }
    let rp_id = origin_url.domain().ok_or_else(failed)?.to_owned();
    let origin = origin_url.origin().ascii_serialization();
    let webauthn = WebauthnBuilder::new(&rp_id, &Url::parse(&origin).map_err(|_| failed())?)
        .map_err(|_| failed())?
        .rp_name("Bluefin")
        .build()
        .map_err(|_| failed())?;
    let mut browser_page = origin_url;
    browser_page
        .path_segments_mut()
        .map_err(|()| failed())?
        .pop_if_empty()
        .extend(["Bluefin", "Accounts", "Mesh", "Passkey"]);
    Ok(WebIdentity {
        webauthn,
        rp_id,
        origin,
        browser_page,
    })
}

fn logical_origin(address: &ServerAddress) -> String {
    // identity() is a route-independent, 64-character SHA-256 digest of the
    // existing endpoint, certificate and service pins. Split it into valid
    // DNS labels, under the reserved .invalid namespace, without DNS lookup.
    let identity = address.identity();
    format!(
        "https://{}.{}.mesh.bluefin.invalid",
        &identity[..32],
        &identity[32..]
    )
}

impl Configuration {
    pub(super) fn legacy(
        published_url: &str,
        web_launch_url: Option<&str>,
        native_config: Option<&NativePasskeyConfig>,
    ) -> Result<Self, ApiError> {
        let web = web_identity(published_url)?;
        let origin = web.origin.clone();
        let native_passkeys = native_config.map(native::Profile::new).transpose()?;
        Self::compose(Some(web), origin, web_launch_url, native_passkeys)
    }

    pub(super) fn builtin(
        published_url: Option<&str>,
        address: &ServerAddress,
        web_launch_url: Option<&str>,
        native_config: Option<&NativePasskeyConfig>,
    ) -> Result<Self, ApiError> {
        let web = published_url.and_then(|url| match web_identity(url) {
            Ok(profile) => Some(profile),
            Err(_) => {
                tracing::warn!(
                    "legacy web credentials are unavailable; built-in key Connect remains enabled"
                );
                None
            }
        });
        let native_passkeys = native_config.and_then(|config| match native::Profile::new(config) {
            Ok(profile) => Some(profile),
            Err(_) => {
                tracing::warn!(
                    "legacy native credentials are unavailable; built-in key Connect remains enabled"
                );
                None
            }
        });
        // A valid explicitly configured native RP also supplied the legacy
        // origin before built-in keys were introduced. Preserve that route.
        let web = web.or_else(|| {
            native_passkeys
                .as_ref()
                .and(native_config)
                .and_then(|config| web_identity(&config.origin).ok())
        });
        let origin = web
            .as_ref()
            .map_or_else(|| logical_origin(address), |profile| profile.origin.clone());
        Self::compose(web, origin, web_launch_url, native_passkeys)
    }

    fn compose(
        web: Option<WebIdentity>,
        origin: String,
        web_launch_url: Option<&str>,
        native_passkeys: Option<native::Profile>,
    ) -> Result<Self, ApiError> {
        // Only a real configured web profile may supply the default launch.
        // The internal routing origin is deliberately never a web launch.
        let default_launch = web
            .as_ref()
            .map(|profile| format!("{}/web/bluefin/", profile.origin));
        let web_launch = web_launch_url
            .or(default_launch.as_deref())
            .map(WebLaunchBase::parse)
            .transpose()
            .map_err(|_| failed())?;
        let (webauthn, rp_id, browser_page) = match web {
            Some(profile) => (
                Some(profile.webauthn),
                profile.rp_id,
                Some(profile.browser_page),
            ),
            None => (None, String::new(), None),
        };
        Ok(Self {
            webauthn,
            native_passkeys,
            rp_id,
            origin,
            browser_page,
            web_launch,
        })
    }
}
