use ::laravel::container::Inject;
use ::laravel::http::{Method, Next, Redirect as HttpRedirect, Request, Response, StatusCode, middleware};

use crate::integration::service::{RedirectService, RequestInfo};
use crate::rules::normalize_path;

/// Intercepts `404` responses: redirects them when an active rule matches, otherwise records the missing URL.
///
/// The flow, as in the PHP middleware:
///
/// 1. Let the request through and look at the response. Anything but `404` is returned unchanged.
/// 2. When `REDIRECT_404_ENABLED` is off, or the path matches an ignore pattern, return the `404` unchanged.
/// 3. Look the path up in the rules (cache, then database; the query string is ignored). A rule found: count the hit
///    and answer with its status and `Location`. The query string of the request is not carried over.
/// 4. No rule: record the missing URL (database and/or log) and return the original `404`.
///
/// Only `GET` and `HEAD` requests are handled. The PHP middleware also redirected and logged `POST` and other
/// methods, which turns a failed form post into a `GET` and fills `missing_urls` with scanner noise.
///
/// A database or cache failure never changes the response: it is logged and the original `404` is returned.
///
/// The provider registers it as global middleware when the package is enabled, so it also sees requests that match no
/// route. Remove it with `middleware.remove::<handle_404_redirect>()` to place it yourself.
#[middleware]
pub async fn handle_404_redirect(service: Inject<RedirectService>, request: Request, next: Next) -> Response {
    let handled_method = matches!(*request.method(), Method::GET | Method::HEAD);
    let path = normalize_path(request.path());
    let info = RequestInfo::from_request(&request);
    let response = next.run(request).await;

    if response.status() != StatusCode::NOT_FOUND || !handled_method || !service.config().enabled {
        return response;
    }

    if service.config().is_ignored(&path) {
        return response;
    }

    let rule = match service.find_redirect(&path).await {
        Ok(rule) => rule,
        Err(error) => {
            tracing::error!(%error, url = %path, "redirect404: the rule lookup failed");

            return response;
        }
    };

    if let Some(rule) = rule {
        let Some((location, code)) = RedirectService::response_for(&rule) else {
            tracing::warn!(
                id = rule.id,
                "redirect404: refusing to redirect to an unsafe target or code"
            );

            return response;
        };

        if let Err(error) = service.increment_hits(&rule).await {
            tracing::error!(%error, id = rule.id, "redirect404: failed to count the redirect hit");
        }

        return Response::new(HttpRedirect::to(location).status(code));
    }

    service.record_missing(&path, &info).await;

    response
}
