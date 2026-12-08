//! Pre-bake quality configuration for the compiler TUI.
//! See: `context/lib/build_pipeline.md`.

use std::io::{self, Stdout};
use std::panic::AssertUnwindSafe;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::bake_fidelity::BakeFidelity;
use crate::reflection_probes::{CaptureReach, ProbeTile};
use crate::{
    Args, lightmap_bake, logger::LogSink, resolve_lightmap_density, resolve_sh_density_fidelity,
    sh_bake, sh_density,
};

use super::tui_terminal::{TuiSession, panic_message};

pub(crate) enum ConfigOutcome {
    Start(TuiSession),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormOutcome {
    Start,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BuildMode {
    IncrementalBuild,
    Production,
}

impl BuildMode {
    fn toggle(&mut self) {
        *self = match self {
            Self::IncrementalBuild => Self::Production,
            Self::Production => Self::IncrementalBuild,
        };
    }

    fn label(self) -> &'static str {
        match self {
            Self::IncrementalBuild => "Incremental build",
            Self::Production => "Production",
        }
    }

    fn guidance(self) -> &'static str {
        match self {
            Self::IncrementalBuild => {
                "Warm cache: reuses unchanged bakes at the mover fidelity below (fast, not shippable)."
            }
            Self::Production => {
                "Every stage baked, movers at high fidelity, no cache read or written (slow, shippable)."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigField {
    ProbeSpacing,
    LightmapDensity,
    ShDensityFidelity,
    SoftShadowSamples,
    DirectionTexelScale,
    ReflectionProbeTile,
    BuildMode,
    BakeFidelity,
    ReflectionProbeReach,
}

impl ConfigField {
    const ALL: [Self; 9] = [
        Self::ProbeSpacing,
        Self::LightmapDensity,
        Self::ShDensityFidelity,
        Self::SoftShadowSamples,
        Self::DirectionTexelScale,
        Self::ReflectionProbeTile,
        Self::BuildMode,
        Self::BakeFidelity,
        Self::ReflectionProbeReach,
    ];

    fn is_numeric(self) -> bool {
        !matches!(
            self,
            Self::ReflectionProbeTile | Self::BuildMode | Self::BakeFidelity
        )
    }

    fn next(self, delta: isize) -> Self {
        let index = Self::ALL
            .iter()
            .position(|field| *field == self)
            .expect("config field is listed");
        let len = Self::ALL.len() as isize;
        let index = (index as isize + delta).rem_euclid(len) as usize;
        Self::ALL[index]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DensitySource {
    Cli,
    MapKvp,
    Default,
}

impl DensitySource {
    fn label(self) -> &'static str {
        match self {
            Self::Cli => "CLI",
            Self::MapKvp => "map KVP",
            Self::Default => "default",
        }
    }
}

#[derive(Clone, Debug)]
struct FormState {
    input: String,
    output: String,
    probe_spacing: String,
    lightmap_density: String,
    sh_density_fidelity: String,
    soft_shadow_samples: String,
    direction_texel_scale: String,
    /// The reflection-probe tile both build modes capture at.
    probe_tile: ProbeTile,
    lightmap_density_touched: bool,
    sh_density_fidelity_touched: bool,
    density_source: DensitySource,
    sh_density_fidelity_source: DensitySource,
    build_mode: BuildMode,
    /// The mover-bounce fidelity an incremental build bakes; Production
    /// always bakes high and names none.
    fidelity: BakeFidelity,
    /// The reflection-probe reach in metres a `low` build captures at;
    /// empty for the default, twice each probe's box corner. Kept through a
    /// switch to `high` or Production, which capture full reach and name
    /// none, so switching back emits what the row shows.
    probe_reach: String,
    selected: ConfigField,
    editing: Option<ConfigField>,
    validation_error: Option<String>,
}

impl FormState {
    fn from_args(
        args: &Args,
        worldspawn_lightmap_density: Option<f32>,
        worldspawn_sh_density_fidelity: Option<f32>,
    ) -> Self {
        let density_source = if args.lightmap_density.is_some() {
            DensitySource::Cli
        } else if worldspawn_lightmap_density.is_some() {
            DensitySource::MapKvp
        } else {
            DensitySource::Default
        };
        let sh_density_fidelity_source = if args.sh_density_fidelity.is_some() {
            DensitySource::Cli
        } else if worldspawn_sh_density_fidelity.is_some() {
            DensitySource::MapKvp
        } else {
            DensitySource::Default
        };
        Self {
            input: args.input.display().to_string(),
            output: args.output.display().to_string(),
            probe_spacing: args.probe_spacing.to_string(),
            lightmap_density: resolve_lightmap_density(
                args.lightmap_density,
                worldspawn_lightmap_density,
            )
            .to_string(),
            sh_density_fidelity: resolve_sh_density_fidelity(
                args.sh_density_fidelity,
                worldspawn_sh_density_fidelity,
            )
            .to_string(),
            soft_shadow_samples: args.soft_shadow_samples.to_string(),
            direction_texel_scale: args.direction_texel_scale.to_string(),
            probe_tile: args.reflection_probe_tile,
            // The screen is gated off for CLI density overrides. Keep the form
            // defensive anyway: a density supplied to this form is already an
            // explicit value and should not be discarded if it is confirmed.
            lightmap_density_touched: args.lightmap_density.is_some(),
            sh_density_fidelity_touched: args.sh_density_fidelity.is_some(),
            density_source,
            sh_density_fidelity_source,
            // `--no-cache` bypasses the cache without asking for a ship bake,
            // so only `--release` starts the form in Production.
            build_mode: if args.release {
                BuildMode::Production
            } else {
                BuildMode::IncrementalBuild
            },
            fidelity: args.bake_mode().fidelity(),
            probe_reach: args
                .reflection_probe_reach
                .map(|metres| metres.to_string())
                .unwrap_or_default(),
            selected: ConfigField::ProbeSpacing,
            editing: None,
            validation_error: None,
        }
    }

    fn density_source_label(&self) -> &'static str {
        if self.lightmap_density_touched {
            "screen"
        } else {
            self.density_source.label()
        }
    }

    fn sh_density_fidelity_source_label(&self) -> &'static str {
        if self.sh_density_fidelity_touched {
            "screen"
        } else {
            self.sh_density_fidelity_source.label()
        }
    }

    /// Whether the reach row applies: an incremental build at fidelity
    /// `low`, the only build that clips. Elsewhere it is inert.
    fn reach_applies(&self) -> bool {
        self.build_mode == BuildMode::IncrementalBuild && self.fidelity == BakeFidelity::Low
    }

    /// Whether `field` takes typing now: a numeric row, the reach row only
    /// where it applies.
    fn editable(&self, field: ConfigField) -> bool {
        field.is_numeric() && (field != ConfigField::ReflectionProbeReach || self.reach_applies())
    }

    fn value(&self, field: ConfigField) -> Option<&str> {
        match field {
            ConfigField::ProbeSpacing => Some(&self.probe_spacing),
            ConfigField::ReflectionProbeReach => Some(&self.probe_reach),
            ConfigField::LightmapDensity => Some(&self.lightmap_density),
            ConfigField::ShDensityFidelity => Some(&self.sh_density_fidelity),
            ConfigField::SoftShadowSamples => Some(&self.soft_shadow_samples),
            ConfigField::DirectionTexelScale => Some(&self.direction_texel_scale),
            ConfigField::ReflectionProbeTile
            | ConfigField::BuildMode
            | ConfigField::BakeFidelity => None,
        }
    }

    fn value_mut(&mut self, field: ConfigField) -> Option<&mut String> {
        match field {
            ConfigField::ProbeSpacing => Some(&mut self.probe_spacing),
            ConfigField::ReflectionProbeReach => Some(&mut self.probe_reach),
            ConfigField::LightmapDensity => Some(&mut self.lightmap_density),
            ConfigField::ShDensityFidelity => Some(&mut self.sh_density_fidelity),
            ConfigField::SoftShadowSamples => Some(&mut self.soft_shadow_samples),
            ConfigField::DirectionTexelScale => Some(&mut self.direction_texel_scale),
            ConfigField::ReflectionProbeTile
            | ConfigField::BuildMode
            | ConfigField::BakeFidelity => None,
        }
    }

    fn commit_selected(&mut self) -> bool {
        if !self.editable(self.selected) {
            self.validation_error = None;
            self.editing = None;
            return true;
        }

        match validate_field(
            self.selected,
            self.value(self.selected)
                .expect("numeric fields have values"),
        ) {
            Ok(_) => {
                self.validation_error = None;
                self.editing = None;
                true
            }
            Err(error) => {
                self.validation_error = Some(error);
                false
            }
        }
    }

    fn validate_all(&mut self) -> bool {
        for field in ConfigField::ALL {
            if !self.editable(field) {
                continue;
            }
            if let Err(error) = validate_field(field, self.value(field).expect("numeric value")) {
                self.selected = field;
                self.validation_error = Some(error);
                return false;
            }
        }
        self.validation_error = None;
        self.editing = None;
        true
    }

    fn move_selection(&mut self, delta: isize) {
        if self.commit_selected() {
            self.selected = self.selected.next(delta);
        }
    }

    fn append_character(&mut self, character: char) {
        let field = self.selected;
        if !self.editable(field) || !(character.is_ascii_digit() || character == '.') {
            return;
        }

        if self.editing != Some(field) {
            self.value_mut(field).expect("numeric field").clear();
            self.editing = Some(field);
        }
        let value = self.value_mut(field).expect("numeric field");
        if character == '.' && value.contains('.') {
            return;
        }
        value.push(character);
        if field == ConfigField::LightmapDensity {
            self.lightmap_density_touched = true;
        }
        if field == ConfigField::ShDensityFidelity {
            self.sh_density_fidelity_touched = true;
        }
        self.validation_error = None;
    }

    fn backspace(&mut self) {
        let field = self.selected;
        if !self.editable(field) {
            return;
        }
        self.editing = Some(field);
        self.value_mut(field).expect("numeric field").pop();
        if field == ConfigField::LightmapDensity {
            self.lightmap_density_touched = true;
        }
        if field == ConfigField::ShDensityFidelity {
            self.sh_density_fidelity_touched = true;
        }
        self.validation_error = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ValidatedField {
    Metric(f32),
    Samples(u32),
    DirectionTexelScale(u32),
    /// Metres, or `None` for the default.
    Reach(Option<f32>),
}

/// Apply the parser's quality limits to an in-progress form field.
fn validate_field(field: ConfigField, value: &str) -> Result<ValidatedField, String> {
    match field {
        ConfigField::ProbeSpacing | ConfigField::LightmapDensity => {
            let parsed = value
                .parse::<f32>()
                .map_err(|_| "must be a positive number of meters".to_owned())?;
            if !parsed.is_finite() || parsed <= 0.0 {
                return Err("must be a positive number of meters".to_owned());
            }
            Ok(ValidatedField::Metric(parsed))
        }
        ConfigField::ShDensityFidelity => {
            let parsed = value
                .parse::<f32>()
                .map_err(|_| "must be a positive finite multiplier".to_owned())?;
            if !parsed.is_finite() || parsed <= 0.0 {
                return Err("must be a positive finite multiplier".to_owned());
            }
            Ok(ValidatedField::Metric(parsed))
        }
        ConfigField::SoftShadowSamples => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| "must be an integer".to_owned())?;
            if parsed < lightmap_bake::SOFT_PROBE_SAMPLES {
                return Err(format!(
                    "must be >= {} (the probe-set floor)",
                    lightmap_bake::SOFT_PROBE_SAMPLES
                ));
            }
            Ok(ValidatedField::Samples(parsed))
        }
        ConfigField::DirectionTexelScale => {
            let parsed = value
                .parse::<u32>()
                .map_err(|_| "must be a positive power of two".to_owned())?;
            if parsed == 0
                || !parsed.is_power_of_two()
                || parsed > lightmap_bake::MIN_ATLAS_DIMENSION
            {
                return Err(format!(
                    "must be a positive power of two no larger than {}",
                    lightmap_bake::MIN_ATLAS_DIMENSION
                ));
            }
            Ok(ValidatedField::DirectionTexelScale(parsed))
        }
        ConfigField::ReflectionProbeReach => {
            if value.is_empty() {
                return Ok(ValidatedField::Reach(None));
            }
            CaptureReach::parse_metres(value)
                .map(|metres| ValidatedField::Reach(Some(metres)))
                .map_err(|_| {
                    "must be a distance in metres, 0 or more (0 is full reach); empty is the \
                     default"
                        .to_owned()
                })
        }
        ConfigField::ReflectionProbeTile | ConfigField::BuildMode | ConfigField::BakeFidelity => {
            unreachable!("choice rows have no numeric buffer")
        }
    }
}

/// Write a confirmed, fully validated form into the build arguments.
fn apply_outcome(args: &mut Args, form: &FormState) -> Result<(), String> {
    let metric = |field| -> Result<f32, String> {
        match validate_field(field, form.value(field).expect("numeric value"))? {
            ValidatedField::Metric(value) => Ok(value),
            ValidatedField::Samples(_) => unreachable!("metric field validated as samples"),
            ValidatedField::DirectionTexelScale(_) | ValidatedField::Reach(_) => {
                unreachable!("metric field validated as another kind")
            }
        }
    };
    let samples = match validate_field(
        ConfigField::SoftShadowSamples,
        form.value(ConfigField::SoftShadowSamples)
            .expect("numeric value"),
    )? {
        ValidatedField::Samples(value) => value,
        ValidatedField::Metric(_) => unreachable!("sample field validated as metric"),
        ValidatedField::DirectionTexelScale(_) | ValidatedField::Reach(_) => {
            unreachable!("sample field validated as another kind")
        }
    };
    let direction_texel_scale = match validate_field(
        ConfigField::DirectionTexelScale,
        form.value(ConfigField::DirectionTexelScale)
            .expect("numeric value"),
    )? {
        ValidatedField::DirectionTexelScale(value) => value,
        ValidatedField::Metric(_) | ValidatedField::Samples(_) | ValidatedField::Reach(_) => {
            unreachable!("direction scale field validated as another kind")
        }
    };
    // Only a `low` incremental build clips; any other names no reach, as
    // the parser refuses one beside `high` or `--release`.
    let reach = if form.reach_applies() {
        match validate_field(ConfigField::ReflectionProbeReach, &form.probe_reach)? {
            ValidatedField::Reach(reach) => reach,
            _ => unreachable!("reach field validated as another kind"),
        }
    } else {
        None
    };

    args.probe_spacing = metric(ConfigField::ProbeSpacing)?;
    args.soft_shadow_samples = samples;
    args.direction_texel_scale = direction_texel_scale;
    args.reflection_probe_tile = form.probe_tile;
    args.reflection_probe_reach = reach;
    args.lightmap_density = form
        .lightmap_density_touched
        .then(|| metric(ConfigField::LightmapDensity))
        .transpose()?;
    args.sh_density_fidelity = form
        .sh_density_fidelity_touched
        .then(|| metric(ConfigField::ShDensityFidelity))
        .transpose()?;
    match form.build_mode {
        BuildMode::IncrementalBuild => {
            // A CLI `--no-cache` stays: it bypasses the cache at the chosen
            // fidelity, never a ship bake.
            args.release = false;
            args.bake_fidelity = Some(form.fidelity);
        }
        BuildMode::Production => {
            // `release` alone selects the exact ship path, which bypasses
            // the cache itself and always bakes high, so it names no
            // fidelity and needs no `no_cache`.
            args.release = true;
            args.no_cache = false;
            args.bake_fidelity = None;
        }
    }
    Ok(())
}

/// Run the pre-bake form in an interactive session. Confirming the form keeps
/// that session alive for the bake TUI, while cancellation and errors restore
/// the normal terminal as the session drops.
pub(crate) fn run_config_screen(
    args: &mut Args,
    worldspawn_lightmap_density: Option<f32>,
    worldspawn_sh_density_fidelity: Option<f32>,
    logs: &LogSink,
) -> anyhow::Result<ConfigOutcome> {
    let mut form = FormState::from_args(
        args,
        worldspawn_lightmap_density,
        worldspawn_sh_density_fidelity,
    );
    let mut session = TuiSession::enter()?;
    // Keep `session` outside the catch boundary. On a configuration panic its
    // terminal and panic-hook guards must be dropped only after the unwind has
    // been caught; `std::panic::set_hook` is forbidden while unwinding.
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let outcome = render_loop(&mut session.terminal.terminal, &mut form)?;
        if outcome == FormOutcome::Start {
            apply_outcome(args, &form).map_err(anyhow::Error::msg)?;
        }
        Ok::<_, anyhow::Error>(outcome)
    }));
    match outcome {
        Ok(Ok(FormOutcome::Start)) => Ok(ConfigOutcome::Start(session)),
        Ok(Ok(FormOutcome::Cancel)) => Ok(ConfigOutcome::Cancel),
        Ok(Err(error)) => Err(error),
        Err(payload) => {
            // Restore cooked mode before re-installing the caller's hook or
            // printing the diagnostic. The panic was caught above, so neither
            // cleanup operation runs during unwinding.
            drop(session);
            logs.print_warning_summary();
            eprintln!(
                "prl-build panicked in the pre-bake configuration TUI: {}",
                panic_message(payload.as_ref())
            );
            std::panic::resume_unwind(payload);
        }
    }
}

fn render_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    form: &mut FormState,
) -> io::Result<FormOutcome> {
    loop {
        terminal.draw(|frame| draw_config(frame, form))?;
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if let Some(outcome) = handle_key(form, key) {
                    return Ok(outcome);
                }
            }
            // Redraw on the next iteration after clearing old cells from the
            // alternate buffer, matching the running-bake screen's behavior.
            Event::Resize(_, _) => terminal.clear()?,
            _ => {}
        }
    }
}

fn handle_key(form: &mut FormState, key: KeyEvent) -> Option<FormOutcome> {
    if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
        return Some(FormOutcome::Cancel);
    }
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => Some(FormOutcome::Cancel),
        KeyCode::Up => {
            form.move_selection(-1);
            None
        }
        KeyCode::Down => {
            form.move_selection(1);
            None
        }
        KeyCode::Tab => {
            let delta = if key.modifiers.contains(KeyModifiers::SHIFT) {
                -1
            } else {
                1
            };
            form.move_selection(delta);
            None
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
            if form.selected == ConfigField::ReflectionProbeTile =>
        {
            // Both build modes honour the tile, so it cycles in either.
            form.probe_tile = form
                .probe_tile
                .cycle(if key.code == KeyCode::Left { -1 } else { 1 });
            form.validation_error = None;
            None
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
            if form.selected == ConfigField::BuildMode =>
        {
            form.build_mode.toggle();
            form.validation_error = None;
            None
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
            if form.selected == ConfigField::BakeFidelity =>
        {
            // Production always bakes high; the field reads it and holds.
            if form.build_mode == BuildMode::IncrementalBuild {
                form.fidelity = match form.fidelity {
                    BakeFidelity::Low => BakeFidelity::High,
                    BakeFidelity::High => BakeFidelity::Low,
                };
            }
            form.validation_error = None;
            None
        }
        KeyCode::Backspace => {
            form.backspace();
            None
        }
        KeyCode::Char(character) => {
            form.append_character(character);
            None
        }
        KeyCode::Enter if form.validate_all() => Some(FormOutcome::Start),
        KeyCode::Enter => None,
        _ => None,
    }
}

#[path = "tui_config_draw.rs"]
mod draw;
use draw::draw_config;

#[cfg(test)]
#[path = "tui_config_tests.rs"]
mod tests;
