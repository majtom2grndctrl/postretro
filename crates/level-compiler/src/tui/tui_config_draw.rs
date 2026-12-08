// Pre-bake configuration screen drawing: the form's sections, rows and guidance as ratatui lines.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity)

use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};

use super::*;

pub(super) fn draw_config(frame: &mut ratatui::Frame<'_>, form: &FormState) {
    let area = frame.area();
    let block = Block::default()
        .title(Span::styled(
            " Pre-bake configuration ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Blue));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(2)])
        .split(inner);
    let mut lines = vec![
        section_heading("Files"),
        Line::default(),
        readonly_line("Input", &form.input),
        readonly_line("Output", &form.output),
        Line::default(),
        section_heading("Bake quality"),
    ];
    append_field(
        &mut lines,
        form,
        ConfigField::ProbeSpacing,
        "SH probe spacing",
        format!("{} m", form.probe_spacing),
        format!(
            "Default {} m; smaller = denser SH / slower.",
            sh_bake::DEFAULT_PROBE_SPACING
        ),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::LightmapDensity,
        "Lightmap density",
        format!(
            "{} m/texel ({})",
            form.lightmap_density,
            form.density_source_label()
        ),
        format!(
            "Default {} m/texel; smaller = finer / slower.",
            lightmap_bake::DEFAULT_TEXEL_DENSITY_METERS
        ),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::ShDensityFidelity,
        "Base SH density fidelity",
        format!(
            "{}× ({})",
            form.sh_density_fidelity,
            form.sh_density_fidelity_source_label()
        ),
        format!(
            "Default {}×; smaller = finer stored SH / larger atlas.",
            sh_density::DEFAULT_SH_DENSITY_FIDELITY
        ),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::SoftShadowSamples,
        "Soft-shadow samples",
        form.soft_shadow_samples.clone(),
        format!(
            "Default {}; higher = softer penumbra / slower (minimum {}).",
            lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT,
            lightmap_bake::SOFT_PROBE_SAMPLES
        ),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::DirectionTexelScale,
        "Direction texel scale",
        format!("{}×", form.direction_texel_scale),
        format!(
            "Default {}×; larger = smaller direction atlas / less detail (power of two 1–{}).",
            lightmap_bake::DIRECTION_TEXEL_SCALE,
            lightmap_bake::MIN_ATLAS_DIMENSION
        ),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::ReflectionProbeTile,
        "Reflection probe tile",
        format!("{}²", form.probe_tile.dimension()),
        "128² iterates fastest; 512² is sharpest. Both build modes honour it, so a \
         Production build ships at the size shown."
            .to_owned(),
    );
    lines.extend([Line::default(), section_heading("Build strategy")]);
    append_field(
        &mut lines,
        form,
        ConfigField::BuildMode,
        "Build mode",
        form.build_mode.label().to_owned(),
        form.build_mode.guidance().to_owned(),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::BakeFidelity,
        "Mover bounce fidelity",
        fidelity_value(form).to_owned(),
        "Low: every mover bakes one posed bounce and keeps the SH base's later ones \
         (fast, approximate). High: each mover's own light_bounces, as shipped (slow)."
            .to_owned(),
    );
    append_field(
        &mut lines,
        form,
        ConfigField::ReflectionProbeReach,
        "Reflection probe reach",
        reach_value(form),
        "Low only: how far each probe's capture sees, never under its own box's farthest \
         corner; past it the Build Summary marks the probe approximate. Empty: twice each \
         box corner. 0: full reach. High and Production always capture full reach."
            .to_owned(),
    );
    if let Some(error) = &form.validation_error {
        lines.push(Line::from(Span::styled(
            format!("Invalid value: {error}"),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), rows[0]);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "[Up/Down] field  [Left/Right] choose  [Enter] start  [Esc/q] cancel",
            Style::default().fg(Color::DarkGray),
        ))),
        rows[1],
    );
}

/// The reach field as the form shows it: inert, and full, at `high` or in
/// Production, which keep the typed value for a switch back.
pub(super) fn reach_value(form: &FormState) -> String {
    if !form.reach_applies() {
        return "full (high fidelity)".to_owned();
    }
    match form.probe_reach.as_str() {
        "" => "twice each box corner".to_owned(),
        metres => format!("{metres} m"),
    }
}

/// The fidelity field as the form shows it: Production bakes high.
pub(super) fn fidelity_value(form: &FormState) -> &'static str {
    match form.build_mode {
        BuildMode::IncrementalBuild => form.fidelity.label(),
        BuildMode::Production => "high (Production)",
    }
}

pub(super) fn section_heading(label: &str) -> Line<'static> {
    Line::from(Span::styled(
        format!("  {label}"),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))
}

pub(super) fn readonly_line(label: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::raw("    "),
        Span::styled(format!("{label:<18}"), Style::default().fg(Color::DarkGray)),
        Span::raw(value.to_owned()),
    ])
}

pub(super) fn append_field(
    lines: &mut Vec<Line<'static>>,
    form: &FormState,
    field: ConfigField,
    label: &str,
    value: String,
    guidance: String,
) {
    lines.push(Line::default());
    lines.push(field_line(form, field, label, &value));
    if form.selected == field {
        lines.push(guidance_line(guidance));
    }
}

pub(super) fn field_line(form: &FormState, field: ConfigField, label: &str, value: &str) -> Line<'static> {
    let selected = form.selected == field;
    let marker = if selected { "> " } else { "  " };
    let style = if selected {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let cursor = if form.editing == Some(field) { "|" } else { "" };
    Line::from(vec![
        Span::raw("    "),
        Span::styled(format!("{label:<26}"), style),
        Span::styled(marker, style),
        Span::styled(format!("{value}{cursor}"), style),
    ])
}

pub(super) fn guidance_line(text: String) -> Line<'static> {
    Line::from(Span::styled(
        format!("        {text}"),
        Style::default().fg(Color::DarkGray),
    ))
}
