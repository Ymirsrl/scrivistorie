//! Field views and the timeline: a type's table, the calendars, the timeline, the paragraph
//! dates (see `docs/calendari.md`).

use axum::extract::{Path, Query, State};
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use cs_core::Actor;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::routes::blocking;
use crate::{ApiError, AppState};

/// Builds the router for the views API: the type table, the calendars, the timeline, and the
/// per-object and per-block dates (get, set, clear).
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spaces/{space}/types/{type}/tabella", get(table))
        .route("/api/spaces/{space}/calendari", get(calendars))
        .route("/api/spaces/{space}/tempo", get(timeline))
        .route("/api/spaces/{space}/objects/{id}/date", get(block_dates).put(set_object_date).delete(clear_object_date))
        .route("/api/spaces/{space}/objects/{id}/date/{block}", put(set_block_date).delete(clear_block_date))
}

/// `GET /api/spaces/{space}/types/{type}/tabella`: the table view of a type: the type's
/// fields as columns and its objects as rows (with the caller's permissions).
async fn table(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, type_key)): Path<(Uuid, String)>,
) -> Result<Json<cs_core::TypeTable>, ApiError> {
    Ok(Json(blocking(move || st.core().type_table(&actor, space, &type_key)).await?))
}

/// Query of the calendars endpoint: the element the calendars are needed for.
#[derive(Deserialize)]
struct CalendarsQuery {
    /// The element they are for: first the calendars of its project, then those at the top.
    #[serde(default)]
    oggetto: Option<Uuid>,
}

/// `GET /api/spaces/{space}/calendari`: returns the calendars that apply to an element (or
/// all), each with its family; the name is disambiguated with the family's scope title when
/// several families are in play.
async fn calendars(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<CalendarsQuery>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(move || {
        let core = st.core();
        core.list_objects(&actor, space)?;
        let cals = core.calendars(space)?;
        let fams = core.families_for(&cals, q.oggetto);
        let many = fams.len() > 1;
        let out: Vec<Value> = fams
            .iter()
            .flat_map(|f| {
                f.calendars.list.iter().map(move |c| {
                    let nome = if many && c.fundamental && !f.scope_title.is_empty() { format!("{} ({})", c.name, f.scope_title) } else { c.name.clone() };
                    json!({ "id": c.id, "nome": nome, "fondamentale": c.fundamental, "famiglia": f.fundamental,
                            "ambito": f.scope, "mesi": c.months, "ere": c.eras, "avvisi": c.warnings })
                })
            })
            .collect();
        Ok(out)
    })
    .await?;
    Ok(Json(json!({ "calendari": out })))
}

/// Query of the timeline endpoint: pick the calendar family by a calendar, by an explicit
/// family id, or by an element near the timeline.
#[derive(Deserialize)]
struct TimelineQuery {
    /// A calendar: the timeline of its family.
    #[serde(default)]
    calendario: Option<Uuid>,
    /// The family (the id of the fundamental calendar).
    #[serde(default)]
    famiglia: Option<Uuid>,
    /// An element: the family that applies to it.
    #[serde(default)]
    vicino: Option<Uuid>,
}

/// `GET /api/spaces/{space}/tempo`: returns the timeline for a calendar family, an explicit
/// family, or the family of a given element (an explicit `famiglia` or `calendario` wins
/// over `vicino`).
async fn timeline(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path(space): Path<Uuid>,
    Query(q): Query<TimelineQuery>,
) -> Result<Json<cs_core::Timeline>, ApiError> {
    let family = q.famiglia.or(q.calendario);
    Ok(Json(blocking(move || st.core().timeline(&actor, space, family, q.vicino)).await?))
}

/// Serializes the dates of an element: one entry per block (`{blocco, valore, testo}`) plus
/// the whole-object date, with both the raw values and the readable text.
fn dates_json(core: &cs_core::Core, actor: &Actor, space: Uuid, id: Uuid) -> cs_core::Result<Value> {
    let list = core.block_dates(actor, space, id)?;
    let out: Vec<Value> = list.into_iter().map(|(b, v, t)| json!({ "blocco": b, "valore": v, "testo": t })).collect();
    let whole = core.object_date(actor, space, id)?.map(|(v, t)| json!({ "valore": v, "testo": t }));
    Ok(json!({ "date": out, "elemento": whole }))
}

/// `GET …/objects/{id}/date`: the dates of an element's blocks and of the element itself:
/// `{date: [{blocco, valore, testo}], elemento: {valore, testo} | null}`.
async fn block_dates(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(blocking(move || dates_json(&st.core(), &actor, space, id)).await?))
}

/// A date in the request body: `{"testo", "calendario"}` (hand-written text, read with the
/// calendar's names) or `{"valore"}` (raw, in the file's own shape).
#[derive(Deserialize)]
struct DateBody {
    /// A hand-written date, read with the calendar's names.
    #[serde(default)]
    testo: Option<String>,
    /// The calendar to read the hand-written date against (default: the element's own).
    #[serde(default)]
    calendario: Option<Uuid>,
    /// The raw date value, in the file's own shape.
    #[serde(default)]
    valore: Option<Value>,
}

/// The date value from the request body: the raw `valore` (when present), a hand-written
/// `testo` parsed against the calendar of the element (or a given `calendario`), or `None` to
/// clear the date.
fn date_value(core: &cs_core::Core, space: Uuid, id: Uuid, body: DateBody) -> cs_core::Result<Option<Value>> {
    match (body.valore, body.testo) {
        (Some(v), _) => Ok(Some(v)),
        (None, Some(t)) => core.parse_story_date(space, Some(id), body.calendario, &t),
        (None, None) => Ok(None),
    }
}

/// `PUT …/objects/{id}/date/{block}`: sets the date of a paragraph block and returns the
/// element's full updated date list. Blocking work runs on the blocking pool.
async fn set_block_date(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, block)): Path<(Uuid, Uuid, Uuid)>,
    Json(body): Json<DateBody>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        blocking(move || {
            let core = st.core();
            let value = date_value(&core, space, id, body)?;
            core.set_block_date(&actor, space, id, block, value)?;
            dates_json(&core, &actor, space, id)
        })
        .await?,
    ))
}

/// `DELETE …/objects/{id}/date/{block}`: removes the date of a paragraph block and returns
/// the element's full updated date list.
async fn clear_block_date(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id, block)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        blocking(move || {
            st.core().set_block_date(&actor, space, id, block, None)?;
            dates_json(&st.core(), &actor, space, id)
        })
        .await?,
    ))
}

/// `PUT …/objects/{id}/date`: sets the whole-object date (the "When" field) and returns the
/// element's full updated date list.
async fn set_object_date(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
    Json(body): Json<DateBody>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        blocking(move || {
            let core = st.core();
            let value = date_value(&core, space, id, body)?;
            core.set_object_date(&actor, space, id, value)?;
            dates_json(&core, &actor, space, id)
        })
        .await?,
    ))
}

/// `DELETE …/objects/{id}/date`: removes the whole-object date and returns the element's full
/// updated date list.
async fn clear_object_date(
    State(st): State<AppState>,
    Extension(actor): Extension<Actor>,
    Path((space, id)): Path<(Uuid, Uuid)>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        blocking(move || {
            st.core().set_object_date(&actor, space, id, None)?;
            dates_json(&st.core(), &actor, space, id)
        })
        .await?,
    ))
}
