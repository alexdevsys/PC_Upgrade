//! Texts of the Optimise section (PLAN phase 7).

use pcu_core::action::Reversibility;
use pcu_core::advice::{Area, Recommendation};
use pcu_core::kb::Profile;
use pcu_knowledge::plan::Group;

use super::{FindingText, Lang, format_bytes, storage_finding_text};

#[derive(Debug)]
pub struct OptStrings {
    pub title: &'static str,
    pub intro: &'static str,
    pub profile: &'static str,
    pub recommendations: &'static str,
    pub plan: &'static str,
    pub plan_hint: &'static str,
    pub loading: &'static str,
    pub measuring: &'static str,
    pub col_change: &'static str,
    pub col_now: &'static str,
    pub col_after: &'static str,
    pub col_risk: &'static str,
    pub col_undo: &'static str,
    pub optional: &'static str,
    pub already_done: &'static str,
    pub nothing_to_do: &'static str,
    pub permanent: &'static str,
    pub permanent_tip: &'static str,
    pub add_selected: &'static str,
    pub added: &'static str,
    pub read_only_hint: &'static str,
    pub refresh: &'static str,
    pub select_recommended: &'static str,
    pub select_none: &'static str,
    pub in_use_by: &'static str,
    pub undo_full: &'static str,
    pub undo_recycle: &'static str,
    pub undo_none: &'static str,
    pub load_errors: &'static str,
}

static ES: OptStrings = OptStrings {
    title: "Optimizar",
    intro: "Elige un perfil: la app propone cambios concretos, cada uno con su impacto, riesgo y forma de deshacerlo. Nada se aplica aquí: lo que marques pasa a «Cambios», donde se revisa y se confirma.",
    profile: "Perfil:",
    recommendations: "Recomendaciones",
    plan: "Cambios propuestos",
    plan_hint: "Marcados: los que recomienda el perfil. Sin marcar: opcionales.",
    loading: "Leyendo inicio, servicios, tareas y unidades…",
    measuring: "Midiendo…",
    col_change: "Cambio",
    col_now: "Ahora",
    col_after: "Después",
    col_risk: "Riesgo",
    col_undo: "Deshacer",
    optional: "opcional",
    already_done: "ya aplicados o sin nada que limpiar (ocultos)",
    nothing_to_do: "Nada que proponer en este grupo.",
    permanent: "definitivo",
    permanent_tip: "Borrar sin pasar por la Papelera. Solo se ofrece para cachés que el programa vuelve a crear.",
    add_selected: "Añadir los marcados a Cambios",
    added: "Añadidos a la lista de cambios pendientes.",
    read_only_hint: "Estás en modo «Solo lectura». Para preparar cambios, elige «Simulación» o «Aplicar» en la sección Cambios.",
    refresh: "Volver a leer",
    select_recommended: "Marcar recomendados",
    select_none: "Desmarcar todo",
    in_use_by: "Cierra antes:",
    undo_full: "Reversible",
    undo_recycle: "Papelera",
    undo_none: "Definitivo",
    load_errors: "Algunas listas no se pudieron leer; el plan puede estar incompleto.",
};

static EN: OptStrings = OptStrings {
    title: "Optimise",
    intro: "Pick a profile: the app proposes concrete changes, each with its impact, risk and how to undo it. Nothing is applied here: what you tick goes to \"Changes\", where it is reviewed and confirmed.",
    profile: "Profile:",
    recommendations: "Recommendations",
    plan: "Proposed changes",
    plan_hint: "Ticked: recommended by the profile. Unticked: optional.",
    loading: "Reading startup, services, tasks and drives…",
    measuring: "Measuring…",
    col_change: "Change",
    col_now: "Now",
    col_after: "After",
    col_risk: "Risk",
    col_undo: "Undo",
    optional: "optional",
    already_done: "already applied or nothing to clean (hidden)",
    nothing_to_do: "Nothing to propose in this group.",
    permanent: "for good",
    permanent_tip: "Delete without the Recycle Bin. Only offered for caches the program rebuilds.",
    add_selected: "Add ticked items to Changes",
    added: "Added to the pending changes.",
    read_only_hint: "You are in \"Read only\" mode. To prepare changes, pick \"Dry run\" or \"Apply\" in the Changes section.",
    refresh: "Read again",
    select_recommended: "Tick recommended",
    select_none: "Untick all",
    in_use_by: "Close first:",
    undo_full: "Reversible",
    undo_recycle: "Recycle Bin",
    undo_none: "Permanent",
    load_errors: "Some lists could not be read; the plan may be incomplete.",
};

impl Lang {
    pub fn opt(self) -> &'static OptStrings {
        match self {
            Lang::Es => &ES,
            Lang::En => &EN,
        }
    }
}

pub fn profile_description(lang: Lang, p: Profile) -> &'static str {
    match (lang, p) {
        (Lang::Es, Profile::Conservative) => {
            "No desactiva nada del sistema: solo propone limpiar temporales y volcados. Para quien no quiere riesgos."
        }
        (Lang::Es, Profile::Balanced) => {
            "Quita del inicio programas que no hace falta arrancar con Windows, pone en manual servicios que casi no se usan y desactiva tareas de telemetría. Limpia cachés."
        }
        (Lang::Es, Profile::Gaming) => {
            "Lo del perfil Equilibrado más: grabación de Game Bar desactivada, plan de alto rendimiento en sobremesa y algunos servicios más en manual. Nunca toca el antivirus ni las actualizaciones."
        }
        (Lang::En, Profile::Conservative) => {
            "Turns nothing off: only proposes cleaning temporary files and dumps. For those who want no risk."
        }
        (Lang::En, Profile::Balanced) => {
            "Removes programs that need not start with Windows, sets rarely used services to manual and turns off telemetry tasks. Cleans caches."
        }
        (Lang::En, Profile::Gaming) => {
            "Balanced plus: Game Bar recording off, high-performance plan on desktops and a few more services set to manual. Never touches the antivirus or updates."
        }
    }
}

pub fn group_label(lang: Lang, g: Group) -> &'static str {
    match (lang, g) {
        (Lang::Es, Group::Startup) => "Programas de inicio",
        (Lang::Es, Group::Services) => "Servicios",
        (Lang::Es, Group::Tasks) => "Tareas programadas",
        (Lang::Es, Group::Tweaks) => "Ajustes del sistema",
        (Lang::Es, Group::Cleanup) => "Limpieza",
        (Lang::En, Group::Startup) => "Startup programs",
        (Lang::En, Group::Services) => "Services",
        (Lang::En, Group::Tasks) => "Scheduled tasks",
        (Lang::En, Group::Tweaks) => "System settings",
        (Lang::En, Group::Cleanup) => "Cleanup",
    }
}

pub fn area_label(lang: Lang, a: Area) -> &'static str {
    match (lang, a) {
        (Lang::Es, Area::Memory) => "Memoria",
        (Lang::Es, Area::Startup) => "Inicio",
        (Lang::Es, Area::Storage) => "Almacenamiento",
        (Lang::Es, Area::Games) => "Juegos",
        (Lang::En, Area::Memory) => "Memory",
        (Lang::En, Area::Startup) => "Startup",
        (Lang::En, Area::Storage) => "Storage",
        (Lang::En, Area::Games) => "Games",
    }
}

pub fn reversibility_label(lang: Lang, r: Reversibility) -> &'static str {
    let o = lang.opt();
    match r {
        Reversibility::Full => o.undo_full,
        Reversibility::Partial => o.undo_recycle,
        Reversibility::None => o.undo_none,
    }
}

fn t(title: impl Into<String>, detail: impl Into<String>, advice: &str) -> FindingText {
    FindingText { title: title.into(), detail: detail.into(), advice: advice.to_owned() }
}

pub fn recommendation_text(lang: Lang, r: &Recommendation) -> FindingText {
    let es = lang == Lang::Es;
    match r {
        Recommendation::Storage(f) => storage_finding_text(lang, f),
        Recommendation::NoRamCleaners if es => t(
            "Por qué no hay botón de «liberar RAM»",
            "Windows usa la memoria libre como caché de lo que has abierto hace poco; «RAM libre» es RAM desaprovechada.",
            "Los «limpiadores de RAM» vacían esa caché: el número baja un momento, pero lo siguiente que abras tarda más y Windows vuelve a llenarla. Si falta memoria de verdad, la solución es cerrar o quitar del inicio lo que la ocupa (vista Rendimiento) o ampliarla.",
        ),
        Recommendation::NoRamCleaners => t(
            "Why there is no \"free up RAM\" button",
            "Windows uses free memory as a cache of what you opened recently; \"free RAM\" is wasted RAM.",
            "RAM cleaners empty that cache: the number drops for a moment, but the next thing you open is slower and Windows fills it again. If memory is really short, close or remove from startup what uses it (Performance view), or add more.",
        ),
        Recommendation::KeepPageFile if es => t(
            "Deja el archivo de paginación en automático",
            "Desactivarlo o fijarlo muy pequeño no acelera nada.",
            "Sin él, cuando se acaba la memoria los programas se cierran con errores en lugar de ir algo más lentos, y Windows no puede guardar volcados de errores. Si el disco del sistema es un HDD, lo que ayuda es pasar a SSD.",
        ),
        Recommendation::KeepPageFile => t(
            "Keep the page file on automatic",
            "Turning it off or making it tiny does not speed anything up.",
            "Without it, running out of memory makes programs crash instead of slowing down a little, and Windows cannot save crash dumps. If the system disk is an HDD, moving to an SSD is what helps.",
        ),
        Recommendation::LowRam { total } if es => t(
            "Poca memoria para el uso actual",
            format!("El equipo tiene {} utilizables.", format_bytes(lang, *total)),
            "Con menos de 8 GB, navegador y programas en segundo plano obligan a usar el disco como memoria. Quita del inicio lo que no necesites y, si es posible, amplía a 16 GB: es la mejora más notable en este caso.",
        ),
        Recommendation::LowRam { total } => t(
            "Little memory for today's use",
            format!("This PC has {} usable.", format_bytes(lang, *total)),
            "Below 8 GB, a browser and background programs force Windows to use the disk as memory. Remove what you do not need from startup and, if possible, upgrade to 16 GB: it is the most noticeable improvement here.",
        ),
        Recommendation::RamForGaming { total } if es => t(
            "Memoria justa para jugar",
            format!("El equipo tiene {} utilizables.", format_bytes(lang, *total)),
            "Muchos juegos actuales piden 16 GB. Antes de jugar, cierra el navegador y lo que no uses (el detector de la vista Rendimiento te dice qué ocupa más).",
        ),
        Recommendation::RamForGaming { total } => t(
            "Tight memory for gaming",
            format!("This PC has {} usable.", format_bytes(lang, *total)),
            "Many current games ask for 16 GB. Before playing, close the browser and anything you are not using (the Performance view shows what uses most).",
        ),
        Recommendation::ManyStartupApps { enabled } if es => t(
            "Muchos programas arrancan con Windows",
            format!("{enabled} entradas de inicio activadas."),
            "Cada una alarga el arranque y ocupa memoria todo el día. Revisa la sección Inicio: lo que no uses a diario se puede abrir cuando haga falta.",
        ),
        Recommendation::ManyStartupApps { enabled } => t(
            "Many programs start with Windows",
            format!("{enabled} enabled startup entries."),
            "Each one makes start-up longer and uses memory all day. Review the Startup section: what you do not use daily can be opened when needed.",
        ),
        Recommendation::StorageSense if es => t(
            "Activa el Sensor de almacenamiento",
            "Es la limpieza automática de Windows (Configuración › Sistema › Almacenamiento).",
            "Vacía temporales y la Papelera antigua por sí solo, sin programas de terceros. Combínalo con las propuestas de limpieza de abajo.",
        ),
        Recommendation::StorageSense => t(
            "Turn on Storage Sense",
            "Windows' own automatic cleanup (Settings › System › Storage).",
            "It empties temporary files and old Recycle Bin items by itself, with no third-party program. Combine it with the cleanup proposals below.",
        ),
        Recommendation::GameLibraryOnHdd { path, ssd_available } if es => t(
            "Biblioteca de juegos en un disco duro mecánico",
            path.clone(),
            if *ssd_available {
                "Tienes un SSD: mueve allí los juegos que más uses desde su propio lanzador (Steam y Epic permiten mover un juego sin volver a descargarlo). Las cargas y los tirones al moverte por el mapa mejoran mucho."
            } else {
                "Los juegos actuales cargan mucho más rápido desde un SSD; uno SATA o NVMe para los juegos que más uses es la mejora más notable."
            },
        ),
        Recommendation::GameLibraryOnHdd { path, ssd_available } => t(
            "Game library on a mechanical hard disk",
            path.clone(),
            if *ssd_available {
                "You have an SSD: move the games you play most there from their own launcher (Steam and Epic can move a game without downloading it again). Loads and stutter while moving around improve a lot."
            } else {
                "Current games load much faster from an SSD; a SATA or NVMe one for the games you play most is the most noticeable upgrade."
            },
        ),
    }
}
