//! Texts of the Startup and Services sections (ADR-010). Fixed strings in
//! `InvStrings`; one exhaustive `match` per enum so a new variant without a
//! text is a compile error. Knowledge-base texts come with the base itself.

use pcu_core::inventory::{ServiceState, StartKind, StartupLocation, StartupState, TaskState, TriggerKind};
use pcu_core::kb::{Advice, Condition, Profile, Text};

use super::Lang;

#[derive(Debug)]
pub struct InvStrings {
    pub tab_entries: &'static str,
    pub tab_tasks: &'static str,
    pub loading: &'static str,
    pub error: &'static str,
    pub profile: &'static str,
    pub profile_tip: &'static str,
    pub search_hint: &'static str,
    pub col_name: &'static str,
    pub col_state: &'static str,
    pub col_location: &'static str,
    pub col_kb: &'static str,
    pub col_risk: &'static str,
    pub col_advice: &'static str,
    pub col_start: &'static str,
    pub col_triggers: &'static str,
    pub col_last_run: &'static str,
    pub unknown: &'static str,
    pub unknown_detail: &'static str,
    pub enabled: &'static str,
    pub disabled: &'static str,
    pub only_third_party: &'static str,
    pub only_third_party_tip: &'static str,
    pub only_at_startup: &'static str,
    pub hidden_badge: &'static str,
    pub hidden_tip: &'static str,
    pub svc_filter: &'static str,
    pub svc_all: &'static str,
    pub svc_running: &'static str,
    pub svc_automatic: &'static str,
    pub svc_third_party: &'static str,
    pub svc_known: &'static str,
    pub select_hint: &'static str,
    pub d_what: &'static str,
    pub d_impact: &'static str,
    pub d_note: &'static str,
    pub d_revert: &'static str,
    pub d_sources: &'static str,
    pub d_reviewed: &'static str,
    pub d_by_profile: &'static str,
    pub d_command: &'static str,
    pub d_location: &'static str,
    pub d_binary: &'static str,
    pub d_account: &'static str,
    pub d_description: &'static str,
    pub d_dependencies: &'static str,
    pub d_dependents: &'static str,
    pub d_author: &'static str,
    pub d_actions: &'static str,
    pub d_user: &'static str,
    pub d_elevated: &'static str,
    pub d_next_run: &'static str,
    pub d_default_start: &'static str,
    pub none: &'static str,
    pub never: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    pub display_only: &'static str,
    pub conditions_unmet: &'static str,
    pub per_user_note: &'static str,
    pub config_denied: &'static str,
    pub startup_tasks_note: &'static str,
    pub read_only_note: &'static str,
}

static ES: InvStrings = InvStrings {
    tab_entries: "Programas de inicio",
    tab_tasks: "Tareas programadas",
    loading: "Leyendo…",
    error: "No se pudo leer",
    profile: "Perfil",
    profile_tip: "Solo cambia las recomendaciones que se muestran. En esta versión no se modifica nada.",
    search_hint: "Buscar…",
    col_name: "Nombre",
    col_state: "Estado",
    col_location: "Origen",
    col_kb: "Ficha",
    col_risk: "Riesgo",
    col_advice: "Recomendación",
    col_start: "Inicio",
    col_triggers: "Desencadenadores",
    col_last_run: "Última ejecución",
    unknown: "Desconocido",
    unknown_detail: "No está en la base de conocimiento. Se muestran sus datos, sin recomendación: si no sabes qué es, déjalo como está.",
    enabled: "Activado",
    disabled: "Desactivado",
    only_third_party: "Solo de terceros",
    only_third_party_tip: "Oculta las tareas de la carpeta \\Microsoft\\ (las de Windows).",
    only_at_startup: "Solo al arrancar o iniciar sesión",
    hidden_badge: "oculta",
    hidden_tip: "Tarea marcada como oculta: el Programador de tareas no la muestra por defecto.",
    svc_filter: "Mostrar",
    svc_all: "Todos",
    svc_running: "En ejecución",
    svc_automatic: "Automáticos",
    svc_third_party: "De terceros",
    svc_known: "Con ficha",
    select_hint: "Selecciona un elemento para ver qué es y qué se recomienda.",
    d_what: "Qué es",
    d_impact: "Impacto",
    d_note: "Nota",
    d_revert: "Cómo se deshace",
    d_sources: "Fuentes",
    d_reviewed: "Revisado",
    d_by_profile: "Recomendación por perfil",
    d_command: "Comando",
    d_location: "Ubicación",
    d_binary: "Ejecutable",
    d_account: "Cuenta",
    d_description: "Descripción",
    d_dependencies: "Depende de",
    d_dependents: "Lo necesitan",
    d_author: "Autor",
    d_actions: "Acciones",
    d_user: "Se ejecuta como",
    d_elevated: "Con privilegios máximos",
    d_next_run: "Próxima ejecución",
    d_default_start: "Inicio de fábrica",
    none: "ninguno",
    never: "nunca",
    yes: "sí",
    no: "no",
    display_only: "Solo informativo: la app nunca cambiará esta entrada.",
    conditions_unmet: "Se recomienda mantener porque no se ha podido comprobar:",
    per_user_note: "Servicio por usuario: Windows crea una copia por sesión a partir de una plantilla.",
    config_denied: "Su configuración solo se puede leer como administrador.",
    startup_tasks_note: "Además, hay tareas programadas que se ejecutan al arrancar o al iniciar sesión (pestaña «Tareas programadas»):",
    read_only_note: "Esta pantalla no cambia nada: los cambios se preparan aquí y se aplican desde Cambios.",
};

static EN: InvStrings = InvStrings {
    tab_entries: "Startup programs",
    tab_tasks: "Scheduled tasks",
    loading: "Reading…",
    error: "Could not read",
    profile: "Profile",
    profile_tip: "Only changes the recommendations shown. Nothing is modified in this version.",
    search_hint: "Search…",
    col_name: "Name",
    col_state: "State",
    col_location: "Source",
    col_kb: "Entry",
    col_risk: "Risk",
    col_advice: "Recommendation",
    col_start: "Startup",
    col_triggers: "Triggers",
    col_last_run: "Last run",
    unknown: "Unknown",
    unknown_detail: "Not in the knowledge base. Its data is shown without a recommendation: if you do not know what it is, leave it as it is.",
    enabled: "Enabled",
    disabled: "Disabled",
    only_third_party: "Third-party only",
    only_third_party_tip: "Hides tasks in the \\Microsoft\\ folder (Windows' own).",
    only_at_startup: "Only at boot or sign-in",
    hidden_badge: "hidden",
    hidden_tip: "Task marked as hidden: Task Scheduler does not show it by default.",
    svc_filter: "Show",
    svc_all: "All",
    svc_running: "Running",
    svc_automatic: "Automatic",
    svc_third_party: "Third-party",
    svc_known: "With entry",
    select_hint: "Select an item to see what it is and what is recommended.",
    d_what: "What it is",
    d_impact: "Impact",
    d_note: "Note",
    d_revert: "How to undo",
    d_sources: "Sources",
    d_reviewed: "Reviewed",
    d_by_profile: "Recommendation by profile",
    d_command: "Command",
    d_location: "Location",
    d_binary: "Executable",
    d_account: "Account",
    d_description: "Description",
    d_dependencies: "Depends on",
    d_dependents: "Needed by",
    d_author: "Author",
    d_actions: "Actions",
    d_user: "Runs as",
    d_elevated: "Highest privileges",
    d_next_run: "Next run",
    d_default_start: "Factory startup type",
    none: "none",
    never: "never",
    yes: "yes",
    no: "no",
    display_only: "Informational only: the app will never change this entry.",
    conditions_unmet: "Keeping it is recommended because this could not be checked:",
    per_user_note: "Per-user service: Windows creates one copy per session from a template.",
    config_denied: "Its configuration can only be read as administrator.",
    startup_tasks_note: "Scheduled tasks that also run at boot or sign-in (\"Scheduled tasks\" tab):",
    read_only_note: "This screen changes nothing: changes are prepared here and applied from Changes.",
};

impl Lang {
    pub fn inv(self) -> &'static InvStrings {
        match self {
            Lang::Es => &ES,
            Lang::En => &EN,
        }
    }

    /// Picks the text of a knowledge-base entry in this language.
    pub fn kb(self, t: &Text) -> &'static str {
        match self {
            Lang::Es => t.es,
            Lang::En => t.en,
        }
    }
}

pub fn profile_label(lang: Lang, p: Profile) -> &'static str {
    match (lang, p) {
        (Lang::Es, Profile::Conservative) => "Conservador",
        (Lang::Es, Profile::Balanced) => "Equilibrado",
        (Lang::Es, Profile::Gaming) => "Gaming",
        (Lang::En, Profile::Conservative) => "Conservative",
        (Lang::En, Profile::Balanced) => "Balanced",
        (Lang::En, Profile::Gaming) => "Gaming",
    }
}

pub fn advice_label(lang: Lang, a: Advice) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match a {
        Advice::Keep => {
            if es {
                "Mantener"
            } else {
                "Keep"
            }
        }
        Advice::Manual => {
            if es {
                "Inicio manual"
            } else {
                "Manual start"
            }
        }
        Advice::Disabled => {
            if es {
                "Desactivar"
            } else {
                "Disable"
            }
        }
        Advice::Delay => {
            if es {
                "Retrasar"
            } else {
                "Delay"
            }
        }
        Advice::CloseWhenGaming => {
            if es {
                "Cerrar al jugar"
            } else {
                "Close when gaming"
            }
        }
        Advice::DisableStartup => {
            if es {
                "Quitar del inicio"
            } else {
                "Remove from startup"
            }
        }
        Advice::Review => {
            if es {
                "Revisar"
            } else {
                "Review"
            }
        }
        Advice::Apply => {
            if es {
                "Aplicar"
            } else {
                "Apply"
            }
        }
        Advice::Propose => {
            if es {
                "Proponer"
            } else {
                "Propose"
            }
        }
    }
}

pub fn condition_label(lang: Lang, c: Condition) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match c {
        Condition::Laptop => {
            if es {
                "que el equipo es un portátil"
            } else {
                "that this is a laptop"
            }
        }
        Condition::Desktop => {
            if es {
                "que el equipo es de sobremesa"
            } else {
                "that this is a desktop"
            }
        }
        Condition::NoPrinter => {
            if es {
                "que no hay impresoras"
            } else {
                "that there is no printer"
            }
        }
        Condition::NoBluetooth => {
            if es {
                "que no hay Bluetooth"
            } else {
                "that there is no Bluetooth"
            }
        }
        Condition::HddSystem => {
            if es {
                "que Windows está en un disco duro"
            } else {
                "that Windows is on a hard drive"
            }
        }
        Condition::Win10 => {
            if es {
                "que es Windows 10"
            } else {
                "that this is Windows 10"
            }
        }
        Condition::Win11 => {
            if es {
                "que es Windows 11"
            } else {
                "that this is Windows 11"
            }
        }
    }
}

pub fn start_label(lang: Lang, k: StartKind) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match k {
        StartKind::Boot => {
            if es {
                "Arranque (controlador)"
            } else {
                "Boot (driver)"
            }
        }
        StartKind::System => {
            if es {
                "Sistema (controlador)"
            } else {
                "System (driver)"
            }
        }
        StartKind::Auto => {
            if es {
                "Automático"
            } else {
                "Automatic"
            }
        }
        StartKind::AutoDelayed => {
            if es {
                "Automático (retrasado)"
            } else {
                "Automatic (delayed)"
            }
        }
        StartKind::Manual => "Manual",
        StartKind::ManualTrigger => {
            if es {
                "Manual (desencadenado)"
            } else {
                "Manual (trigger)"
            }
        }
        StartKind::Disabled => {
            if es {
                "Deshabilitado"
            } else {
                "Disabled"
            }
        }
    }
}

pub fn service_state_label(lang: Lang, s: ServiceState) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match s {
        ServiceState::Running => {
            if es {
                "En ejecución"
            } else {
                "Running"
            }
        }
        ServiceState::Stopped => {
            if es {
                "Detenido"
            } else {
                "Stopped"
            }
        }
        ServiceState::Paused => {
            if es {
                "En pausa"
            } else {
                "Paused"
            }
        }
        ServiceState::Pending => {
            if es {
                "Cambiando…"
            } else {
                "Changing…"
            }
        }
    }
}

pub fn task_state_label(lang: Lang, s: TaskState) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match s {
        TaskState::Unknown => {
            if es {
                "Desconocido"
            } else {
                "Unknown"
            }
        }
        TaskState::Disabled => {
            if es {
                "Deshabilitada"
            } else {
                "Disabled"
            }
        }
        TaskState::Queued => {
            if es {
                "En cola"
            } else {
                "Queued"
            }
        }
        TaskState::Ready => {
            if es {
                "Preparada"
            } else {
                "Ready"
            }
        }
        TaskState::Running => {
            if es {
                "En ejecución"
            } else {
                "Running"
            }
        }
    }
}

pub fn trigger_label(lang: Lang, t: TriggerKind) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match t {
        TriggerKind::Boot => {
            if es {
                "al arrancar"
            } else {
                "at boot"
            }
        }
        TriggerKind::Logon => {
            if es {
                "al iniciar sesión"
            } else {
                "at sign-in"
            }
        }
        TriggerKind::Idle => {
            if es {
                "en inactividad"
            } else {
                "when idle"
            }
        }
        TriggerKind::Time => {
            if es {
                "programada"
            } else {
                "on a schedule"
            }
        }
        TriggerKind::Event => {
            if es {
                "por evento"
            } else {
                "on an event"
            }
        }
        TriggerKind::SessionChange => {
            if es {
                "al cambiar de sesión"
            } else {
                "on session change"
            }
        }
        TriggerKind::Registration => {
            if es {
                "al registrarse"
            } else {
                "on registration"
            }
        }
        TriggerKind::Other => {
            if es {
                "otro"
            } else {
                "other"
            }
        }
    }
}

pub fn startup_state_label(lang: Lang, s: StartupState) -> &'static str {
    match s {
        StartupState::Enabled => lang.inv().enabled,
        StartupState::Disabled => lang.inv().disabled,
    }
}

pub fn location_label(lang: Lang, l: StartupLocation) -> &'static str {
    let es = matches!(lang, Lang::Es);
    match l {
        StartupLocation::UserRun { once: false } => {
            if es {
                "Registro (usuario)"
            } else {
                "Registry (user)"
            }
        }
        StartupLocation::UserRun { once: true } => {
            if es {
                "Registro, una vez (usuario)"
            } else {
                "Registry, once (user)"
            }
        }
        StartupLocation::MachineRun { once: false, wow64: false } => {
            if es {
                "Registro (equipo)"
            } else {
                "Registry (machine)"
            }
        }
        StartupLocation::MachineRun { once: false, wow64: true } => {
            if es {
                "Registro 32 bits (equipo)"
            } else {
                "Registry 32-bit (machine)"
            }
        }
        StartupLocation::MachineRun { once: true, .. } => {
            if es {
                "Registro, una vez (equipo)"
            } else {
                "Registry, once (machine)"
            }
        }
        StartupLocation::UserFolder => {
            if es {
                "Carpeta Inicio (usuario)"
            } else {
                "Startup folder (user)"
            }
        }
        StartupLocation::CommonFolder => {
            if es {
                "Carpeta Inicio (todos)"
            } else {
                "Startup folder (all users)"
            }
        }
        StartupLocation::Policy => {
            if es {
                "Directiva"
            } else {
                "Policy"
            }
        }
        StartupLocation::Winlogon => "Winlogon",
    }
}

/// Unix seconds → `YYYY-MM-DD HH:MM` (the Task Scheduler reports local time).
pub fn format_datetime(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (H. Hinnant), valid for the whole i64 day range we use.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", rem / 3_600, rem % 3_600 / 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_formatting() {
        assert_eq!(format_datetime(0), "1970-01-01 00:00");
        assert_eq!(format_datetime(951_782_400 + 3_660), "2000-02-29 01:01");
        assert_eq!(format_datetime(1_796_083_200), "2026-12-01 00:00");
    }
}
