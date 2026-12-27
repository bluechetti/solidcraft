//! Follow-up dialogs opened only after applying a Scan tool in the window.

use serde_json::Value;
use solidcraft_engine::geom::Seg2Geom as _;
use solidcraft_engine::{Sel, Session};

use crate::SolveApp;
use crate::dialogs::{Dialog, Kind};

pub(crate) enum Handoff {
    EditSurface(String),
    Loft(Vec<u64>),
    Verdict {
        scan: String,
        models: Vec<String>,
    },
    /// Back to Scan Health, which opened the tool, on this scan.
    Survey(String),
}

pub(crate) fn after_apply(d: &Dialog, replies: &[(String, Value)]) -> Option<Handoff> {
    if d.editing.is_some() {
        return None;
    }
    // The tool's own follow-up first, else back to the Scan Health that opened it.
    own_follow_up(d, replies).or_else(|| d.from_survey.clone().map(Handoff::Survey))
}

fn own_follow_up(d: &Dialog, replies: &[(String, Value)]) -> Option<Handoff> {
    if let Some(body) = crate::dialogs_scan_surface::fitted_body(replies) {
        return Some(Handoff::EditSurface(body));
    }
    if matches!(d.kind, Kind::ScanSections(_)) {
        let reply = replies.iter().find(|(id, _)| id == "scan.sections_along_curve")?;
        return Some(Handoff::Loft(reply.1["sketches"].as_array()?.iter().filter_map(Value::as_u64).collect()));
    }
    let reconstruct = matches!(&d.kind, Kind::ScanReconstruct(k) if !k.selected)
        || matches!(&d.kind, Kind::ScanRun(k) if matches!(k.id, "scan.reconstruct_rest" | "scan.to_cad"));
    if !reconstruct {
        return None;
    }
    replies.iter().rev().find_map(|(_, reply)| {
        let scan = reply["body"].as_str()?;
        let verdict = &reply["verdict"];
        let models: Vec<String> = reply["models"].as_array().or_else(|| verdict["models"].as_array()).map_or_else(
            || verdict["model"].as_str().or_else(|| reply["solid"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned).into_iter().collect(),
            |list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        );
        (!models.is_empty()).then_some(Handoff::Verdict { scan: scan.to_owned(), models })
    })
}

pub(crate) fn open(app: &mut SolveApp, handoff: Handoff) {
    match handoff {
        Handoff::EditSurface(body) => {
            crate::dialogs_scan_surface::edit_body(app, &body);
        }
        Handoff::Loft(sketches) => open_loft(app, &sketches),
        Handoff::Survey(scan) => crate::dialogs_scan_survey::open_again(app, &scan),
        Handoff::Verdict { scan, models } => crate::dialogs_scan_verdict::open_for(app, scan, models),
    }
}

fn open_loft(app: &mut SolveApp, sketches: &[u64]) {
    const MAX: usize = 50;
    let state = crate::open_meshing::session_world(&app.session);
    let closed: Vec<Sel> = sketches
        .iter()
        .filter_map(|&id| {
            let sketch = state.sketch(id)?;
            crate::dialogs::sketch_profiles(&app.session, id)
                .into_iter()
                .filter_map(|pick| match pick {
                    Sel::Profile { index, .. } => Some((sketch.profiles.get(index)?.area, pick)),
                    _ => None,
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, pick)| pick)
        })
        .collect();
    let has_solid = state.bodies.iter().any(|b| !b.body.is_mesh() && !b.body.is_surface());
    let (command, mut sections, count) = if closed.len() >= 2 {
        let n = closed.len();
        ("solid.loft", closed.into_iter().take(MAX).collect::<Vec<_>>(), n)
    } else {
        let open: Vec<_> = sketches.iter().filter_map(|&id| open_section(&app.session, id)).collect();
        if open.len() < 2 {
            return;
        }
        let n = open.len();
        ("surface.loft", open.into_iter().take(MAX).flatten().collect(), n)
    };
    app.start(command);
    let Some(d) = app.dialog.as_mut() else { return };
    for input in &mut d.inputs {
        input.items.clear();
    }
    if let Some(input) = d.inputs.first_mut() {
        input.items.append(&mut sections);
    }
    d.active = 0;
    if !has_solid && let Kind::Loft { operation, .. } = &mut d.kind {
        *operation = 0;
    }
    if count > MAX {
        app.set_status(solidcraft_ui_text::tr("ui.scan_loft_section_limit"), false);
    }
}

fn open_section(s: &Session, id: u64) -> Option<Vec<Sel>> {
    let state = crate::open_meshing::session_world(s);
    let entry = state.sketch(id)?;
    let sketch = &entry.sketch;
    let closed: std::collections::BTreeSet<_> = entry.profiles.iter().flat_map(|profile| profile.curve_ids()).collect();
    let picks: Vec<_> = sketch
        .curves
        .iter()
        .filter(|c| !c.construction && !closed.contains(&c.id))
        .map(|c| Sel::SketchCurve { id: c.id.clone(), sketch: Some(id) })
        .collect();
    crate::dialogs_surface::grouped(s, &picks)
        .ok()?
        .into_iter()
        .filter_map(|(chain, indices)| {
            let crate::dialogs_surface::Chain::Sketch { ids, .. } = chain else { return None };
            let length: f64 = ids.iter().filter_map(|id| sketch.curve_index(id)).flat_map(|i| sketch.segs(i)).map(|seg| seg.length()).sum();
            Some((length, indices))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, indices)| indices.into_iter().filter_map(|i| picks.get(i).cloned()).collect())
}
