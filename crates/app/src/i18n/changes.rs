//! Texts of the Changes section (PLAN phase 6): pending changes, previews,
//! confirmation, results and history.

use pcu_core::action::{Action, KnownKey, State};
use pcu_core::batch::{RevertOutcome, StepOutcome};
use pcu_core::journal::RestorePoint;
use pcu_core::{Mode, SysError};

use super::{Lang, location_label, start_label};

#[derive(Debug)]
pub struct ChangeStrings {
    pub title: &'static str,
    pub mode: &'static str,
    pub hint_read_only: &'static str,
    pub hint_dry_run: &'static str,
    pub hint_apply: &'static str,
    pub apply_not_compiled: &'static str,
    pub demo_note: &'static str,
    pub pending: &'static str,
    pub pending_empty: &'static str,
    pub col_change: &'static str,
    pub col_now: &'static str,
    pub col_after: &'static str,
    pub col_risk: &'static str,
    pub needs_admin: &'static str,
    pub needs_admin_tip: &'static str,
    pub reversible: &'static str,
    pub cleanup_not_revertible: &'static str,
    pub no_change: &'static str,
    pub remove: &'static str,
    pub clear: &'static str,
    pub refresh: &'static str,
    pub restore_point: &'static str,
    pub restore_point_tip: &'static str,
    pub apply: &'static str,
    pub confirm_title: &'static str,
    pub confirm_body: &'static str,
    pub confirm_admin: &'static str,
    pub confirm_no_restore: &'static str,
    pub high_risk_ack: &'static str,
    pub confirm_go: &'static str,
    pub cancel: &'static str,
    pub running: &'static str,
    pub result_title: &'static str,
    pub result_aborted: &'static str,
    pub rp: &'static str,
    pub rp_created: &'static str,
    pub rp_disabled: &'static str,
    pub rp_failed_cancelled: &'static str,
    pub step_applied: &'static str,
    pub step_unchanged: &'static str,
    pub step_skipped: &'static str,
    pub revert_applied: &'static str,
    pub history: &'static str,
    pub history_empty: &'static str,
    pub history_skipped: &'static str,
    pub interrupted: &'static str,
    pub batch_aborted: &'static str,
    pub revert_batch: &'static str,
    pub revert_one: &'static str,
    pub reverted: &'static str,
    pub failed: &'static str,
    pub rv_reverted: &'static str,
    pub rv_already: &'static str,
    pub rv_changed: &'static str,
    pub elevated: &'static str,
    pub elevated_tip: &'static str,
    pub elevated_tip_demo: &'static str,
    pub journal_error: &'static str,
    // Inventory buttons
    pub queue_title: &'static str,
    pub queue_read_only: &'static str,
    pub queued: &'static str,
    pub disable_startup: &'static str,
    pub enable_startup: &'static str,
    pub disable_task: &'static str,
    pub enable_task: &'static str,
    pub set_start: &'static str,
    pub queue_driver: &'static str,
    pub enabled: &'static str,
    pub disabled: &'static str,
    pub not_set: &'static str,
}

static ES: ChangeStrings = ChangeStrings {
    title: "Cambios",
    mode: "Modo",
    hint_read_only: "Solo lectura: no se preparan cambios. Elige «Simulación» para preparar cambios y ver qué harían sin aplicarlos.",
    hint_dry_run: "Simulación: puedes preparar cambios y ver el estado actual y el resultado. No se modifica nada.",
    hint_apply: "Aplicar cambios: los cambios confirmados se aplican, se registran en el historial y se pueden revertir.",
    apply_not_compiled: "Esta versión no contiene el código que modifica el sistema: solo ofrece «Solo lectura» y «Simulación».",
    demo_note: "Datos simulados: «Aplicar cambios» solo cambia el equipo de demostración, en memoria. Tu PC no se toca.",
    pending: "Cambios pendientes",
    pending_empty: "No hay cambios pendientes. Añádelos desde Inicio o Servicios, en el panel de detalle de cada elemento.",
    col_change: "Cambio",
    col_now: "Ahora",
    col_after: "Después",
    col_risk: "Riesgo",
    needs_admin: "Admin",
    needs_admin_tip: "Requiere permisos de administrador: Windows lo pedirá una vez (UAC) y el permiso dura hasta cerrar la aplicación.",
    reversible: "Reversible desde el historial.",
    cleanup_not_revertible: "La limpieza no se puede deshacer desde la app: lo enviado a la Papelera se restaura desde ella; lo borrado de forma definitiva (carpetas del sistema o si lo eliges) no se recupera. El resto de cambios sí se revierten desde el historial.",
    no_change: "ya está así",
    remove: "Quitar",
    clear: "Vaciar la lista",
    refresh: "Volver a leer",
    restore_point: "Crear un punto de restauración antes (recomendado)",
    restore_point_tip: "Windows guarda un punto de restauración del sistema antes del lote. Si la protección del sistema está desactivada, se avisa y el lote continúa.",
    apply: "Aplicar cambios…",
    confirm_title: "Confirmar cambios",
    confirm_body: "Se aplicarán estos cambios en orden. Si uno falla, el lote se detiene y puedes revertir lo ya aplicado.",
    confirm_admin: "Algunos cambios necesitan permisos de administrador: Windows mostrará un aviso (UAC) una sola vez por sesión.",
    confirm_no_restore: "No se creará punto de restauración.",
    high_risk_ack: "Entiendo que hay cambios de riesgo alto y quiero aplicarlos.",
    confirm_go: "Aplicar",
    cancel: "Cancelar",
    running: "Aplicando cambios…",
    result_title: "Resultado del último lote",
    result_aborted: "El lote se detuvo antes de terminar.",
    rp: "Punto de restauración",
    rp_created: "creado",
    rp_disabled: "no creado: la protección del sistema está desactivada",
    rp_failed_cancelled: "no se pudo crear (¿se canceló el aviso de administrador?); no se aplicó nada",
    step_applied: "aplicado",
    step_unchanged: "sin cambios (ya estaba así)",
    step_skipped: "no se intentó",
    revert_applied: "Revertir lo aplicado",
    history: "Historial",
    history_empty: "Todavía no se ha aplicado ningún cambio.",
    history_skipped: "líneas del diario no se pudieron leer y se han ignorado",
    interrupted: "Interrumpido: la aplicación se cerró a mitad del lote. Revisa y revierte si hace falta.",
    batch_aborted: "detenido por un error",
    revert_batch: "Revertir lote",
    revert_one: "Revertir",
    reverted: "revertido",
    failed: "falló",
    rv_reverted: "revertido",
    rv_already: "ya estaba en el estado anterior",
    rv_changed: "no revertido: ha cambiado desde entonces y ahora es",
    elevated: "Administrador",
    elevated_tip: "Sesión de administrador activa: el proceso auxiliar elevado se cierra al cerrar la aplicación.",
    elevated_tip_demo: "Sesión de administrador simulada (modo demostración).",
    journal_error: "No se pudo escribir el diario: no se aplicó nada",
    queue_title: "Preparar cambio",
    queue_read_only: "Para preparar cambios, elige el modo «Simulación» o «Aplicar cambios» en la sección Cambios.",
    queued: "En cambios pendientes",
    disable_startup: "Desactivar al iniciar",
    enable_startup: "Activar al iniciar",
    disable_task: "Desactivar tarea",
    enable_task: "Activar tarea",
    set_start: "Cambiar el inicio a:",
    queue_driver: "Es un controlador de arranque o del sistema: la aplicación nunca lo cambia.",
    enabled: "Activado",
    disabled: "Desactivado",
    not_set: "(sin definir)",
};

static EN: ChangeStrings = ChangeStrings {
    title: "Changes",
    mode: "Mode",
    hint_read_only: "Read-only: no changes are prepared. Choose \"Dry run\" to prepare changes and see what they would do without applying them.",
    hint_dry_run: "Dry run: prepare changes and see the current state and the result. Nothing is modified.",
    hint_apply: "Apply changes: confirmed changes are applied, recorded in the history and can be reverted.",
    apply_not_compiled: "This build does not contain the code that modifies the system: only \"Read-only\" and \"Dry run\" are offered.",
    demo_note: "Simulated data: \"Apply changes\" only changes the demo computer, in memory. Your PC is not touched.",
    pending: "Pending changes",
    pending_empty: "No pending changes. Add them from Startup or Services, in each item's detail panel.",
    col_change: "Change",
    col_now: "Now",
    col_after: "After",
    col_risk: "Risk",
    needs_admin: "Admin",
    needs_admin_tip: "Needs administrator rights: Windows asks once (UAC) and the permission lasts until the app closes.",
    reversible: "Can be reverted from the history.",
    cleanup_not_revertible: "Cleanups cannot be undone from the app: files sent to the Recycle Bin are restored from it; files deleted for good (system folders, or if you choose so) cannot be recovered. Every other change can be reverted from the history.",
    no_change: "already set",
    remove: "Remove",
    clear: "Clear the list",
    refresh: "Read again",
    restore_point: "Create a restore point first (recommended)",
    restore_point_tip: "Windows saves a system restore point before the batch. If System Protection is off, you are warned and the batch goes ahead.",
    apply: "Apply changes…",
    confirm_title: "Confirm changes",
    confirm_body: "These changes will be applied in order. If one fails, the batch stops and you can revert what was applied.",
    confirm_admin: "Some changes need administrator rights: Windows will show a prompt (UAC) once per session.",
    confirm_no_restore: "No restore point will be created.",
    high_risk_ack: "I understand some changes are high risk and want to apply them.",
    confirm_go: "Apply",
    cancel: "Cancel",
    running: "Applying changes…",
    result_title: "Result of the last batch",
    result_aborted: "The batch stopped before the end.",
    rp: "Restore point",
    rp_created: "created",
    rp_disabled: "not created: System Protection is off",
    rp_failed_cancelled: "could not be created (was the administrator prompt cancelled?); nothing was applied",
    step_applied: "applied",
    step_unchanged: "unchanged (already set)",
    step_skipped: "not attempted",
    revert_applied: "Revert what was applied",
    history: "History",
    history_empty: "No change has been applied yet.",
    history_skipped: "journal lines could not be read and were ignored",
    interrupted: "Interrupted: the app closed in the middle of the batch. Review and revert if needed.",
    batch_aborted: "stopped by an error",
    revert_batch: "Revert batch",
    revert_one: "Revert",
    reverted: "reverted",
    failed: "failed",
    rv_reverted: "reverted",
    rv_already: "already in its previous state",
    rv_changed: "not reverted: it changed since and now is",
    elevated: "Administrator",
    elevated_tip: "Administrator session active: the elevated helper process closes when the app closes.",
    elevated_tip_demo: "Simulated administrator session (demo mode).",
    journal_error: "The journal could not be written: nothing was applied",
    queue_title: "Prepare a change",
    queue_read_only: "To prepare changes, choose \"Dry run\" or \"Apply changes\" mode in the Changes section.",
    queued: "In pending changes",
    disable_startup: "Disable at startup",
    enable_startup: "Enable at startup",
    disable_task: "Disable task",
    enable_task: "Enable task",
    set_start: "Change start type to:",
    queue_driver: "This is a boot or system driver: the app never changes it.",
    enabled: "Enabled",
    disabled: "Disabled",
    not_set: "(not set)",
};

impl Lang {
    pub fn chg(self) -> &'static ChangeStrings {
        match self {
            Lang::Es => &ES,
            Lang::En => &EN,
        }
    }
}

pub fn mode_label(lang: Lang, m: Mode) -> &'static str {
    let s = lang.strings();
    match m {
        Mode::ReadOnly => s.mode_read_only,
        Mode::DryRun => s.mode_dry_run,
        Mode::Apply => s.mode_apply,
    }
}

fn known_key_label(lang: Lang, k: KnownKey) -> &'static str {
    let es = lang == Lang::Es;
    match k {
        KnownKey::GameDvrEnabled => {
            if es {
                "Grabación en segundo plano de Game Bar"
            } else {
                "Game Bar background recording"
            }
        }
        KnownKey::AppCaptureEnabled => {
            if es {
                "Captura de juegos de Game Bar"
            } else {
                "Game Bar game capture"
            }
        }
        KnownKey::VisualFxSetting => {
            if es {
                "Efectos visuales"
            } else {
                "Visual effects"
            }
        }
        KnownKey::PublishUserActivities => {
            if es {
                "Historial de actividad"
            } else {
                "Activity history"
            }
        }
        KnownKey::AllowTelemetry => {
            if es {
                "Nivel de datos de diagnóstico"
            } else {
                "Diagnostic data level"
            }
        }
    }
}

pub fn power_scheme_label(lang: Lang, guid: &str) -> String {
    let es = lang == Lang::Es;
    match guid {
        "381b4222-f694-41f0-9685-ff5bb260df2e" => (if es { "Equilibrado" } else { "Balanced" }).to_owned(),
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" => (if es { "Alto rendimiento" } else { "High performance" }).to_owned(),
        "a1841308-3542-4e0f-9b29-1c0b2b9b26f3" => (if es { "Economizador" } else { "Power saver" }).to_owned(),
        "e9a42b02-d5df-448d-aa00-03f14749eb61" => {
            (if es { "Máximo rendimiento" } else { "Ultimate performance" }).to_owned()
        }
        other => other.to_owned(),
    }
}

/// What an action changes, in one line (the target is shown separately).
pub fn describe(lang: Lang, action: &Action) -> String {
    let es = lang == Lang::Es;
    match action {
        Action::SetServiceStart { service, .. } => {
            if es {
                format!("Servicio «{service}»: tipo de inicio")
            } else {
                format!("Service \"{service}\": start type")
            }
        }
        Action::SetTaskEnabled { path, .. } => {
            if es {
                format!("Tarea programada {path}")
            } else {
                format!("Scheduled task {path}")
            }
        }
        Action::SetStartupEnabled { location, name, .. } => {
            let loc = location_label(lang, *location);
            if es { format!("Inicio «{name}» ({loc})") } else { format!("Startup \"{name}\" ({loc})") }
        }
        Action::SetRegistryDword { key, .. } => known_key_label(lang, *key).to_owned(),
        Action::SetPowerScheme { .. } => (if es { "Plan de energía" } else { "Power plan" }).to_owned(),
        Action::CleanFolder { id, .. } => {
            let title = pcu_knowledge::cleanup(id)
                .map_or(id.as_str(), |e| if es { e.entry.title.es } else { e.entry.title.en });
            if es { format!("Limpiar: {title}") } else { format!("Clean: {title}") }
        }
    }
}

/// What the change leaves behind, for the "after" column. A cleanup says
/// where the files go instead of "0 files".
pub fn target_text(lang: Lang, action: &Action) -> String {
    let es = lang == Lang::Es;
    match action {
        Action::CleanFolder { permanent: false, .. } => {
            (if es { "a la Papelera" } else { "to the Recycle Bin" }).to_owned()
        }
        Action::CleanFolder { permanent: true, .. } => {
            (if es { "borrado definitivo" } else { "deleted for good" }).to_owned()
        }
        other => state_text(lang, &other.target()),
    }
}

pub fn state_text(lang: Lang, state: &State) -> String {
    let c = lang.chg();
    match state {
        State::ServiceStart(s) => start_label(lang, s.kind()).to_owned(),
        State::Enabled(true) => c.enabled.to_owned(),
        State::Enabled(false) => c.disabled.to_owned(),
        State::Dword(None) => c.not_set.to_owned(),
        State::Dword(Some(v)) => v.to_string(),
        State::PowerScheme(g) => power_scheme_label(lang, g),
        State::Files { files, bytes } => files_text(lang, *files, *bytes),
    }
}

/// `1 234 archivos (1,2 GB)`.
pub fn files_text(lang: Lang, files: u64, bytes: u64) -> String {
    let n = super::format_count(lang, files);
    let size = super::format_bytes(lang, bytes);
    match (lang, files) {
        (Lang::Es, 1) => format!("1 archivo ({size})"),
        (Lang::Es, _) => format!("{n} archivos ({size})"),
        (Lang::En, 1) => format!("1 file ({size})"),
        (Lang::En, _) => format!("{n} files ({size})"),
    }
}

pub fn error_text(lang: Lang, e: &SysError) -> String {
    match e {
        SysError::AccessDenied => lang.strings().requires_admin.to_owned(),
        SysError::Cancelled => (if lang == Lang::Es { "cancelado" } else { "cancelled" }).to_owned(),
        SysError::NotFound => (if lang == Lang::Es { "no encontrado" } else { "not found" }).to_owned(),
        SysError::InUse => (if lang == Lang::Es {
            "en uso: cierra el programa que lo usa y vuelve a intentarlo"
        } else {
            "in use: close the program that uses it and try again"
        })
        .to_owned(),
        other => other.to_string(),
    }
}

pub fn restore_point_text(lang: Lang, rp: &Result<RestorePoint, impl std::fmt::Display>) -> String {
    let c = lang.chg();
    match rp {
        Ok(RestorePoint::Created) => c.rp_created.to_owned(),
        Ok(RestorePoint::ProtectionDisabled) => c.rp_disabled.to_owned(),
        Err(e) => format!("{} ({e})", c.rp_failed_cancelled),
    }
}

pub fn step_text(lang: Lang, s: &StepOutcome) -> String {
    let c = lang.chg();
    match s {
        StepOutcome::Applied { after: Some(State::Files { files, bytes }), .. } if *files > 0 => {
            let left = files_text(lang, *files, *bytes);
            if lang == Lang::Es {
                format!("{} (quedan {left}: en uso o protegidos)", c.step_applied)
            } else {
                format!("{} ({left} left: in use or protected)", c.step_applied)
            }
        }
        StepOutcome::Applied { .. } => c.step_applied.to_owned(),
        StepOutcome::Unchanged => c.step_unchanged.to_owned(),
        StepOutcome::Skipped => c.step_skipped.to_owned(),
        StepOutcome::Failed(e) => format!("{}: {}", c.failed, error_text(lang, e)),
    }
}

pub fn revert_text(lang: Lang, r: &RevertOutcome) -> String {
    let c = lang.chg();
    match r {
        RevertOutcome::Reverted => c.rv_reverted.to_owned(),
        RevertOutcome::AlreadyPrior => c.rv_already.to_owned(),
        RevertOutcome::ChangedSince(now) => format!("{} {}", c.rv_changed, state_text(lang, now)),
        RevertOutcome::Failed(e) => format!("{}: {}", c.failed, error_text(lang, e)),
    }
}

#[cfg(test)]
mod tests {
    use pcu_core::action::ServiceStart;
    use pcu_core::inventory::StartupLocation;

    use super::*;

    #[test]
    fn every_action_kind_is_described_in_both_languages() {
        let actions = [
            Action::SetServiceStart { service: "SysMain".into(), to: ServiceStart::Disabled },
            Action::SetTaskEnabled { path: r"\A\B".into(), enabled: false },
            Action::SetStartupEnabled {
                location: StartupLocation::UserRun { once: false },
                name: "Steam".into(),
                enabled: false,
            },
            Action::SetRegistryDword { key: KnownKey::GameDvrEnabled, value: 0 },
            Action::SetPowerScheme { scheme: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c".into() },
            Action::CleanFolder { id: "user-temp".into(), admin: false, permanent: false },
        ];
        for a in &actions {
            let (es, en) = (describe(Lang::Es, a), describe(Lang::En, a));
            assert!(!es.is_empty() && !en.is_empty());
            assert!(!state_text(Lang::Es, &a.target()).is_empty());
        }
        assert_eq!(state_text(Lang::En, &actions[4].target()), "High performance");
        assert_eq!(state_text(Lang::Es, &State::Dword(None)), "(sin definir)");
        assert_eq!(describe(Lang::En, &actions[5]), "Clean: User temporary files");
        assert_eq!(target_text(Lang::Es, &actions[5]), "a la Papelera");
        assert!(state_text(Lang::Es, &State::Files { files: 2, bytes: 2048 }).starts_with("2 archivos"));
    }
}
