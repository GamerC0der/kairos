use askama::Template;
use axum::extract::State;
use axum::response::Response;

use super::{render, Base, Ctx};
use crate::util::Res;
use crate::St;

#[derive(Template)]
#[template(path = "docs.html")]
struct Page {
    base: Base,
}

pub async fn page(State(st): State<St>, ctx: Ctx) -> Res<Response> {
    let base = Base::new(&st, &ctx, "Kairos for programs").share(
        "Read your participants' focus time with the API you already use for Hackatime.",
        "/docs",
        "website",
    );
    render(&Page { base })
}
