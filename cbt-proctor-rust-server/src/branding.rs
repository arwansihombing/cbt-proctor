use axum::{
    http::{header, StatusCode},
    response::{IntoResponse, Response},
};

const DINAS_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 32" width="120" height="32">
  <rect width="32" height="32" rx="8" fill="#1D4ED8"/>
  <path d="M16 6l8 5v10l-8 5-8-5V11l8-5z" fill="#fff" fill-opacity="0.9"/>
  <text x="40" y="21" font-family="Inter,system-ui,sans-serif" font-size="13" font-weight="700" fill="#0F172A">DINAS</text>
</svg>"##;

const TENANT_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36" width="36" height="36">
  <rect width="36" height="36" rx="10" fill="#2563EB"/>
  <path d="M18 8l10 5v10l-10 5-10-5V13l10-5z" fill="#fff"/>
  <circle cx="18" cy="18" r="3.5" fill="#2563EB"/>
</svg>"##;

pub async fn serve_dinas_svg() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        DINAS_SVG,
    )
        .into_response()
}

pub async fn serve_tenant_svg() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        TENANT_SVG,
    )
        .into_response()
}

/// Injects co-branding `<style>:root{--color-primary:...}</style>` and `data-tenant` into HTML.
pub fn inject_tenant_branding(html: &str, tenant_code: &str, primary_color: &str) -> String {
    let safe_color = if primary_color.starts_with('#')
        && (primary_color.len() == 4 || primary_color.len() == 7)
    {
        primary_color
    } else {
        "#2563EB"
    };
    let safe_code: String = tenant_code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let style_tag = format!("<style>:root{{--color-primary:{safe_color};}}</style>");
    html.replace(
        "<html lang=\"id\">",
        &format!("<html lang=\"id\" data-tenant=\"{safe_code}\">"),
    )
    .replace("</head>", &format!("{style_tag}\n</head>"))
}
