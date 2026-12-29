//! One error type for all pages. People see what happened and what to do, the log sees the cause.

use crate::pages::Page;
use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};

#[derive(Debug)]
pub enum AppError {
    NotFound,
    Forbidden,
    /// No profile yet or no longer valid.
    Login,
    /// Signed in, but too long ago for this.
    SignInAgain,
    /// Something the person can fix, in their words.
    Invalid(String),
    Internal(anyhow::Error),
}

pub type Result<T, E = AppError> = std::result::Result<T, E>;

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError::Internal(e.into())
    }
}

#[derive(Template)]
#[template(path = "pages/error.html")]
struct ErrorPage {
    page: Page,
    title: &'static str,
    text: String,
    login: bool,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let login = matches!(self, AppError::SignInAgain);
        let (status, title, text) = match self {
            AppError::Login => return Redirect::to("/login").into_response(),
            AppError::NotFound => (
                StatusCode::NOT_FOUND,
                "Abgehängt",
                "Diese Seite gibt es nicht oder nicht mehr.".to_owned(),
            ),
            AppError::SignInAgain => (
                StatusCode::FORBIDDEN,
                "Melde dich kurz neu an",
                format!(
                    "Das geht nur in den ersten {} Minuten nach dem Anmelden. So kann es niemand ändern, der dein Gerät offen findet.",
                    crate::auth::FRESH_MINUTES
                ),
            ),
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "Nicht für dich",
                "Das können nur die Leute, die diese Instanz betreuen.".to_owned(),
            ),
            AppError::Invalid(text) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Das passt noch nicht",
                text,
            ),
            AppError::Internal(e) => {
                tracing::error!("{e:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Da klemmt etwas",
                    "Der Fehler steht im Protokoll der Instanz. Versuch es gleich noch einmal."
                        .to_owned(),
                )
            }
        };
        let page = ErrorPage {
            page: Page::bare(title),
            title,
            text,
            login,
        };
        (status, Html(page.render().unwrap_or_default())).into_response()
    }
}
