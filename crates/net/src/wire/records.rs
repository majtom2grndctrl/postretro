// Entity lifecycle record validation at the raw wire boundary.
// See: context/lib/networking.md

use super::*;

impl RawEntityRecord {
    /// Validate this raw record into a typed [`EntityRecord`]. Rejects unknown
    /// `record_kind` values and propagates any per-component validation failure;
    /// the overloaded id/reason fields are interpreted per the record's kind.
    pub fn validate(&self) -> Result<EntityRecord, ValidationError> {
        match self.record_kind {
            RECORD_KIND_FULL_BASELINE => {
                let components = self.validate_components()?;
                let last_processed_client_tick = self.validate_movement_metadata(&components)?;
                let entity_class = self.validate_entity_class(&components)?;
                let active_weapon_archetype = self.validate_active_weapon_metadata(&components)?;
                let assist_facts = self.validate_assist_facts()?;
                let action_prompt = self.validate_action_prompt()?;
                let npc_equipment = self.validate_npc_equipment()?;
                let takes_up_space = self.validate_spaced_body(&components)?;
                let weapon_action = self.validate_weapon_action(&components)?;
                let weapon_mode = self.validate_weapon_mode()?;
                self.validate_projectile_presentation(&components, entity_class.as_deref())?;
                self.validate_presentation_binding(&components, entity_class.as_deref())?;
                Ok(EntityRecord::FullBaseline {
                    network_id: self.network_id,
                    baseline_id: self.baseline_id_or_ref,
                    last_processed_client_tick,
                    local_player: self.local_player,
                    assist_facts,
                    action_prompt,
                    entity_class,
                    active_weapon_archetype,
                    npc_equipment,
                    components,
                    projectile_presentation: self.projectile_presentation,
                    presentation_binding: self.presentation_binding,
                    rays_pass: self.rays_pass,
                    takes_up_space,
                    weapon_action,
                    weapon_mode,
                })
            }
            RECORD_KIND_DELTA => {
                let components = self.validate_components()?;
                let last_processed_client_tick = self.validate_movement_metadata(&components)?;
                let entity_class = self.validate_entity_class(&components)?;
                let active_weapon_archetype = self.validate_active_weapon_metadata(&components)?;
                let assist_facts = self.validate_assist_facts()?;
                let action_prompt = self.validate_action_prompt()?;
                let npc_equipment = self.validate_npc_equipment()?;
                let takes_up_space = self.validate_spaced_body(&components)?;
                let weapon_action = self.validate_weapon_action(&components)?;
                let weapon_mode = self.validate_weapon_mode()?;
                self.validate_projectile_presentation(&components, entity_class.as_deref())?;
                self.validate_presentation_binding(&components, entity_class.as_deref())?;
                Ok(EntityRecord::Delta {
                    network_id: self.network_id,
                    baseline_ref: self.baseline_id_or_ref,
                    new_baseline_id: self.new_baseline_id_or_tombstone_id,
                    last_processed_client_tick,
                    local_player: self.local_player,
                    assist_facts,
                    action_prompt,
                    entity_class,
                    active_weapon_archetype,
                    npc_equipment,
                    components,
                    projectile_presentation: self.projectile_presentation,
                    presentation_binding: self.presentation_binding,
                    rays_pass: self.rays_pass,
                    takes_up_space,
                    weapon_action,
                    weapon_mode,
                })
            }
            // Despawn is tombstone-only. It carries no component state and no
            // metadata: no pawn state to ack and no descriptor class to materialize.
            RECORD_KIND_DESPAWN => {
                if self.has_last_processed_client_tick
                    || self.last_processed_client_tick != 0
                    || self.local_player
                    || self.carries_assist_fields()
                    || self.action_prompt.is_some()
                    || self.has_entity_class
                    || !self.entity_class.is_empty()
                    || self.has_active_weapon_archetype
                    || !self.active_weapon_archetype.is_empty()
                    || self.projectile_presentation.is_some()
                    || self.presentation_binding.is_some()
                    || self.carries_npc_equipment_fields()
                    || self.rays_pass
                    || self.takes_up_space.is_some()
                    || self.weapon_action.is_some()
                    || self.weapon_mode != 0
                {
                    return Err(ValidationError::MetadataOnDespawn);
                }
                if !self.components.is_empty() {
                    return Err(ValidationError::ComponentsOnDespawn);
                }
                Ok(EntityRecord::Despawn {
                    network_id: self.network_id,
                    tombstone_id: self.new_baseline_id_or_tombstone_id,
                    reason: self.reason,
                })
            }
            other => Err(ValidationError::UnknownRecordKind(other)),
        }
    }

    fn validate_presentation_binding(
        &self,
        components: &[ComponentPayload],
        entity_class: Option<&str>,
    ) -> Result<(), ValidationError> {
        let has_transform = components
            .iter()
            .any(|p| matches!(p, ComponentPayload::Transform(_)));
        let has_state = components.iter().any(|p| {
            matches!(
                p,
                ComponentPayload::LightState(_)
                    | ComponentPayload::FogState(_)
                    | ComponentPayload::EmitterState(_)
                    | ComponentPayload::EmissiveState(_)
            )
        });
        if let Some(binding) = self.presentation_binding {
            if binding.kind > MAX_PRESENTATION_BINDING_KIND
                || !binding.origin.iter().all(|v| v.is_finite())
                || entity_class.is_some()
                || has_transform
                || !has_state
            {
                return Err(ValidationError::InvalidPresentationBinding);
            }
        } else if has_state && !has_transform {
            return Err(ValidationError::PresentationStateWithoutTransform);
        }
        Ok(())
    }

    fn validate_projectile_presentation(
        &self,
        components: &[ComponentPayload],
        entity_class: Option<&str>,
    ) -> Result<(), ValidationError> {
        if let Some(facts) = self.projectile_presentation
            && (!facts.is_valid()
                || entity_class.is_none()
                || !components
                    .iter()
                    .any(|p| matches!(p, ComponentPayload::Transform(t) if t.all_finite())))
        {
            return Err(ValidationError::InvalidProjectilePresentation);
        }
        Ok(())
    }

    fn validate_components(&self) -> Result<Vec<ComponentPayload>, ValidationError> {
        self.components
            .iter()
            .map(RawComponentPayload::validate)
            .collect()
    }

    /// Validate this record's movement-authority metadata against its (already
    /// validated) components, returning the typed `last_processed_client_tick`.
    ///
    /// Rules:
    /// - `has_last_processed_client_tick = false` with a nonzero tick is malformed.
    /// - ack/local-player metadata is only valid on a record carrying a
    ///   `PlayerMovementState`; on any other record it is rejected.
    fn validate_movement_metadata(
        &self,
        components: &[ComponentPayload],
    ) -> Result<Option<u32>, ValidationError> {
        // The raw flag must be internally consistent before anything else: a "tick
        // absent" flag cannot ride a real tick value.
        if !self.has_last_processed_client_tick && self.last_processed_client_tick != 0 {
            return Err(ValidationError::MalformedTickMetadata {
                last_processed_client_tick: self.last_processed_client_tick,
            });
        }

        let carries_movement = components
            .iter()
            .any(|c| matches!(c, ComponentPayload::PlayerMovementState(_)));
        let carries_metadata = self.has_last_processed_client_tick || self.local_player;

        if carries_metadata && !carries_movement {
            return Err(ValidationError::MovementMetadataWithoutMovement);
        }

        Ok(self
            .has_last_processed_client_tick
            .then_some(self.last_processed_client_tick))
    }

    /// Validate this record's `entity_class` metadata against its (already validated)
    /// components, returning the typed `Option<String>`. Called only for non-despawn
    /// records — a despawn carrying any `entity_class` is rejected up front in
    /// [`RawEntityRecord::validate`] (`MetadataOnDespawn`).
    ///
    /// Rules:
    /// - `has_entity_class = false` with a non-empty class is malformed.
    /// - `has_entity_class = true` with an empty class is malformed.
    /// - an `entity_class` is valid only on a record carrying at least one
    ///   structurally-valid finite `Transform` payload (its position/rotation/scale
    ///   are all finite). It no longer requires a `PlayerMovementState`: a snapshot
    ///   tells the client "this remote entity is descriptor class X" so it can
    ///   materialize the matching mesh, and that presentation entity rides the wire
    ///   as a `Transform` only. The finiteness gate is the registry-blind
    ///   [`WireTransform::all_finite`] — the same check that backs the `Transform`
    ///   component payload — so a class can never name a descriptor backed by a
    ///   non-finite pose. (A non-finite `Transform` is already rejected at
    ///   component validation with `NonFiniteTransform`; this re-checks finiteness so
    ///   the rule is self-contained and an empty/non-Transform record with a class is
    ///   still rejected.)
    fn validate_entity_class(
        &self,
        components: &[ComponentPayload],
    ) -> Result<Option<String>, ValidationError> {
        // The flag must be internally consistent first: an "absent" flag cannot ride a
        // real (non-empty) class value.
        if !self.has_entity_class && !self.entity_class.is_empty() {
            return Err(ValidationError::MalformedEntityClassMetadata);
        }

        if self.has_entity_class {
            if self.entity_class.is_empty() {
                return Err(ValidationError::EmptyEntityClassMetadata);
            }
            let carries_finite_transform = components.iter().any(|c| match c {
                ComponentPayload::Transform(t) => t.all_finite(),
                ComponentPayload::PlayerMovementState(_)
                | ComponentPayload::TeleporterState(_)
                | ComponentPayload::GhostLinkState(_)
                | ComponentPayload::StatusPresence(_) => false,
                ComponentPayload::MeshAnimationState(_) => false,
                ComponentPayload::KinematicMoverState(_)
                | ComponentPayload::LightState(_)
                | ComponentPayload::FogState(_)
                | ComponentPayload::EmitterState(_)
                | ComponentPayload::EmissiveState(_) => false,
            });
            if !carries_finite_transform {
                return Err(ValidationError::EntityClassWithoutTransform);
            }
            Ok(Some(self.entity_class.clone()))
        } else {
            Ok(None)
        }
    }

    /// Validate this record's active-weapon metadata against its components. Unlike
    /// `entity_class`, this identity is player-pawn state and therefore requires a
    /// `PlayerMovementState` payload on the same non-despawn record.
    fn validate_active_weapon_metadata(
        &self,
        components: &[ComponentPayload],
    ) -> Result<Option<String>, ValidationError> {
        if (!self.has_active_weapon_archetype && !self.active_weapon_archetype.is_empty())
            || (self.has_active_weapon_archetype && self.active_weapon_archetype.is_empty())
        {
            return Err(ValidationError::MalformedActiveWeaponMetadata);
        }

        if self.has_active_weapon_archetype
            && !components
                .iter()
                .any(|component| matches!(component, ComponentPayload::PlayerMovementState(_)))
        {
            return Err(ValidationError::ActiveWeaponMetadataWithoutMovement);
        }

        Ok(self
            .has_active_weapon_archetype
            .then(|| self.active_weapon_archetype.clone()))
    }
}
