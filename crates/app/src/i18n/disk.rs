//! Texts of the Disks section (ADR-010): fixed strings in `DiskStrings`, and
//! one exhaustive `match` per language for cleanup categories and storage
//! findings, so a new variant without text is a compile error.

use pcu_core::disk::{CleanupKind, MediaKind, Risk, StorageFinding};

use super::findings::FindingText;
use super::{Lang, format_bytes, format_percent};

#[derive(Debug)]
pub struct DiskStrings {
    pub title: &'static str,
    pub loading_volumes: &'static str,
    pub volumes_error: &'static str,
    pub system_badge: &'static str,
    pub free: &'static str,
    pub scan: &'static str,
    pub scan_busy: &'static str,
    pub scanning: &'static str,
    pub cancel: &'static str,
    pub cancelled: &'static str,
    pub scan_error: &'static str,
    pub dirs: &'static str,
    pub files: &'static str,
    pub threads: &'static str,
    pub result_of: &'static str,
    pub on_disk: &'static str,
    pub size_mode: &'static str,
    pub size_logical: &'static str,
    pub size_logical_tip: &'static str,
    pub size_on_disk: &'static str,
    pub size_on_disk_tip: &'static str,
    pub tab_tree: &'static str,
    pub tab_top: &'static str,
    pub tab_map: &'static str,
    pub tab_cleanup: &'static str,
    pub col_name: &'static str,
    pub col_size: &'static str,
    pub col_share: &'static str,
    pub col_files: &'static str,
    pub col_folder: &'static str,
    pub other_files: &'static str,
    pub status_denied: &'static str,
    pub status_reparse: &'static str,
    pub status_error: &'static str,
    pub note_denied: &'static str,
    pub note_reparse: &'static str,
    pub note_hardlinks: &'static str,
    pub note_no_allocation: &'static str,
    pub map_up: &'static str,
    pub map_hint: &'static str,
    pub cleanup_note: &'static str,
    pub cleanup_none: &'static str,
    pub cleanup_total: &'static str,
    pub cleanup_total_low: &'static str,
    pub risk: &'static str,
    pub risk_low: &'static str,
    pub risk_medium: &'static str,
    pub risk_high: &'static str,
    pub findings_title: &'static str,
    pub findings_none: &'static str,
    pub media_hdd: &'static str,
    pub media_sata: &'static str,
    pub media_nvme: &'static str,
    pub media_ssd: &'static str,
    pub media_removable: &'static str,
    pub media_network: &'static str,
    pub media_unknown: &'static str,
}

pub static ES: DiskStrings = DiskStrings {
    title: "Discos",
    loading_volumes: "Leyendo las unidades…",
    volumes_error: "No se pudieron leer las unidades",
    system_badge: "Windows",
    free: "libres",
    scan: "Analizar",
    scan_busy: "Ya hay un análisis en curso.",
    scanning: "Analizando",
    cancel: "Cancelar",
    cancelled: "Análisis cancelado.",
    scan_error: "No se pudo analizar la unidad",
    dirs: "carpetas",
    files: "archivos",
    threads: "hilos",
    result_of: "Resultado de",
    on_disk: "en disco",
    size_mode: "Tamaño:",
    size_logical: "Lógico",
    size_logical_tip: "El tamaño de los datos de cada archivo (lo que muestra el Explorador en «Tamaño»).",
    size_on_disk: "En disco",
    size_on_disk_tip: "El espacio que ocupa realmente: tiene en cuenta clústeres, compresión, archivos dispersos y archivos de OneDrive solo en la nube. Es lo que se recupera al borrar.",
    tab_tree: "Árbol",
    tab_top: "Archivos más grandes",
    tab_map: "Mapa",
    tab_cleanup: "Limpieza (propuestas)",
    col_name: "Nombre",
    col_size: "Tamaño",
    col_share: "% de la carpeta",
    col_files: "Archivos",
    col_folder: "Carpeta",
    other_files: "otros archivos",
    status_denied: "sin acceso (requiere administrador)",
    status_reparse: "enlace: no se sigue",
    status_error: "no se pudo leer",
    note_denied: "carpetas sin acceso: su contenido no se cuenta (requieren administrador)",
    note_reparse: "enlaces (junctions, accesos simbólicos) no se siguen para no contar nada dos veces",
    note_hardlinks: "archivos con enlaces físicos se cuentan una sola vez",
    note_no_allocation: "Esta unidad no informa del tamaño en disco: se muestra el tamaño lógico.",
    map_up: "↑ Subir",
    map_hint: "Haz clic en una carpeta para entrar en ella.",
    cleanup_note: "Solo son propuestas: esta versión de PC_Upgrade no borra nada. La limpieza con vista previa, confirmación y posibilidad de deshacer llegará en una fase posterior.",
    cleanup_none: "No se han encontrado carpetas conocidas que se puedan limpiar.",
    cleanup_total: "Total en propuestas",
    cleanup_total_low: "de ellos, riesgo bajo",
    risk: "Riesgo",
    risk_low: "bajo",
    risk_medium: "medio",
    risk_high: "alto",
    findings_title: "Avisos de almacenamiento",
    findings_none: "Sin avisos.",
    media_hdd: "Disco duro (HDD)",
    media_sata: "SSD SATA",
    media_nvme: "SSD NVMe",
    media_ssd: "SSD",
    media_removable: "Extraíble",
    media_network: "Red",
    media_unknown: "Desconocido",
};

pub static EN: DiskStrings = DiskStrings {
    title: "Disks",
    loading_volumes: "Reading drives…",
    volumes_error: "Could not read the drives",
    system_badge: "Windows",
    free: "free",
    scan: "Analyse",
    scan_busy: "An analysis is already running.",
    scanning: "Analysing",
    cancel: "Cancel",
    cancelled: "Analysis cancelled.",
    scan_error: "Could not analyse the drive",
    dirs: "folders",
    files: "files",
    threads: "threads",
    result_of: "Result for",
    on_disk: "on disk",
    size_mode: "Size:",
    size_logical: "Logical",
    size_logical_tip: "The size of each file's data (what Explorer shows as \"Size\").",
    size_on_disk: "On disk",
    size_on_disk_tip: "The space actually used: accounts for clusters, compression, sparse files and cloud-only OneDrive files. It is what deleting would free.",
    tab_tree: "Tree",
    tab_top: "Largest files",
    tab_map: "Map",
    tab_cleanup: "Cleanup (proposals)",
    col_name: "Name",
    col_size: "Size",
    col_share: "% of folder",
    col_files: "Files",
    col_folder: "Folder",
    other_files: "other files",
    status_denied: "no access (requires administrator)",
    status_reparse: "link: not followed",
    status_error: "could not be read",
    note_denied: "folders without access: their content is not counted (they require administrator)",
    note_reparse: "links (junctions, symbolic links) are not followed so nothing is counted twice",
    note_hardlinks: "hard-linked files are counted once",
    note_no_allocation: "This drive does not report the size on disk: the logical size is shown.",
    map_up: "↑ Up",
    map_hint: "Click a folder to open it.",
    cleanup_note: "These are proposals only: this version of PC_Upgrade deletes nothing. Cleanup with preview, confirmation and undo comes in a later phase.",
    cleanup_none: "No known folders that can be cleaned were found.",
    cleanup_total: "Total in proposals",
    cleanup_total_low: "of which low risk",
    risk: "Risk",
    risk_low: "low",
    risk_medium: "medium",
    risk_high: "high",
    findings_title: "Storage notices",
    findings_none: "No notices.",
    media_hdd: "Hard disk (HDD)",
    media_sata: "SATA SSD",
    media_nvme: "NVMe SSD",
    media_ssd: "SSD",
    media_removable: "Removable",
    media_network: "Network",
    media_unknown: "Unknown",
};

impl Lang {
    pub fn disk(self) -> &'static DiskStrings {
        match self {
            Lang::Es => &ES,
            Lang::En => &EN,
        }
    }
}

pub fn media_label(lang: Lang, media: MediaKind) -> &'static str {
    let s = lang.disk();
    match media {
        MediaKind::Hdd => s.media_hdd,
        MediaKind::SataSsd => s.media_sata,
        MediaKind::NvmeSsd => s.media_nvme,
        MediaKind::OtherSsd => s.media_ssd,
        MediaKind::Removable => s.media_removable,
        MediaKind::Network => s.media_network,
        MediaKind::Unknown => s.media_unknown,
    }
}

pub fn risk_label(lang: Lang, risk: Risk) -> &'static str {
    let s = lang.disk();
    match risk {
        Risk::Low => s.risk_low,
        Risk::Medium => s.risk_medium,
        Risk::High => s.risk_high,
    }
}

/// Integer with thousands separators ("12.345" / "12,345").
pub fn format_count(lang: Lang, n: u64) -> String {
    let sep = match lang {
        Lang::Es => '.',
        Lang::En => ',',
    };
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

/// Title and explanation of a cleanup category.
pub fn cleanup_text(lang: Lang, kind: CleanupKind) -> (&'static str, &'static str) {
    use CleanupKind as K;
    match lang {
        Lang::Es => match kind {
            K::UserTemp => (
                "Temporales de tu usuario",
                "Archivos que los programas dejan al instalar o trabajar. Casi siempre se pueden borrar; los que estén en uso se saltan.",
            ),
            K::WindowsTemp => (
                "Temporales de Windows",
                "Restos de instalaciones y actualizaciones. Leerlos y borrarlos requiere administrador.",
            ),
            K::BrowserCache => (
                "Caché de navegadores",
                "Copias de páginas e imágenes para cargar más rápido. Se regeneran solas; tras borrarlas, las webs tardan algo más la primera vez. No incluye historial, contraseñas ni cookies.",
            ),
            K::ShaderCache => (
                "Caché de sombreadores (DirectX y drivers)",
                "El driver y los juegos la reconstruyen; los primeros arranques después pueden tener tirones.",
            ),
            K::AppCache => (
                "Cachés de aplicaciones",
                "Discord, VS Code, Spotify… Se regeneran al usarlas. Hay que cerrar la aplicación antes de limpiar.",
            ),
            K::UpdateCache => (
                "Descargas de Windows Update",
                "Paquetes de actualizaciones ya instaladas. Solo es seguro limpiar si no hay ninguna actualización en curso o pendiente de reinicio. Requiere administrador.",
            ),
            K::DeliveryOptimization => (
                "Optimización de distribución",
                "Copias de actualizaciones compartidas con otros equipos. Windows las limpia solo; también se puede vaciar desde Configuración.",
            ),
            K::CrashDumps => (
                "Volcados de memoria",
                "Se crean cuando un programa o Windows falla. Solo sirven para diagnosticar ese fallo.",
            ),
            K::ErrorReports => (
                "Informes de errores de Windows",
                "Informes ya enviados o en cola. No afectan al funcionamiento del equipo.",
            ),
            K::WindowsOld => (
                "Windows anterior (Windows.old)",
                "Permite volver a la versión anterior de Windows durante unos días tras actualizar. Si se borra, ya no se puede volver atrás. Windows lo elimina solo pasado ese plazo.",
            ),
            K::RecycleBin => (
                "Papelera de reciclaje",
                "Archivos que ya borraste. Vaciarla es definitivo: revisa antes que no necesitas nada.",
            ),
            K::Installers => (
                "Instaladores en Descargas",
                "Archivos .exe y .msi descargados. Muchos ya están instalados, pero algunos pueden ser difíciles de volver a conseguir: revísalos uno a uno.",
            ),
        },
        Lang::En => match kind {
            K::UserTemp => (
                "Your temporary files",
                "Files programs leave behind while installing or working. Almost always safe to delete; files in use are skipped.",
            ),
            K::WindowsTemp => (
                "Windows temporary files",
                "Leftovers from installations and updates. Reading and deleting them requires administrator.",
            ),
            K::BrowserCache => (
                "Browser caches",
                "Copies of pages and images to load faster. They rebuild themselves; afterwards websites load a little slower the first time. Does not include history, passwords or cookies.",
            ),
            K::ShaderCache => (
                "Shader caches (DirectX and drivers)",
                "The driver and games rebuild them; the first launches afterwards may stutter.",
            ),
            K::AppCache => (
                "Application caches",
                "Discord, VS Code, Spotify… They rebuild as you use the apps. Close the application before cleaning.",
            ),
            K::UpdateCache => (
                "Windows Update downloads",
                "Packages of updates already installed. Only safe to clean when no update is in progress or waiting for a restart. Requires administrator.",
            ),
            K::DeliveryOptimization => (
                "Delivery Optimization",
                "Copies of updates shared with other computers. Windows cleans them itself; they can also be emptied from Settings.",
            ),
            K::CrashDumps => {
                ("Memory dumps", "Created when a program or Windows crashes. Only useful to diagnose that crash.")
            }
            K::ErrorReports => {
                ("Windows error reports", "Reports already sent or queued. They do not affect how the computer works.")
            }
            K::WindowsOld => (
                "Previous Windows (Windows.old)",
                "Lets you go back to the previous Windows version for a few days after an upgrade. Once deleted, you cannot go back. Windows removes it itself after that period.",
            ),
            K::RecycleBin => {
                ("Recycle Bin", "Files you already deleted. Emptying it is final: check first that you need nothing.")
            }
            K::Installers => (
                "Installers in Downloads",
                "Downloaded .exe and .msi files. Many are already installed, but some may be hard to get again: review them one by one.",
            ),
        },
    }
}

fn t(title: String, detail: String, advice: &str) -> FindingText {
    FindingText { title, detail, advice: advice.to_owned() }
}

pub fn storage_finding_text(lang: Lang, f: &StorageFinding) -> FindingText {
    let share = |free: u64, total: u64| format_percent(lang, (free as f64 * 100.0 / total.max(1) as f64) as f32);
    match (lang, f) {
        (Lang::Es, StorageFinding::LowFreeSpace { root, free, total, .. }) => t(
            format!("Poco espacio libre en {root}"),
            format!(
                "Quedan {} de {} ({}).",
                format_bytes(lang, *free),
                format_bytes(lang, *total),
                share(*free, *total)
            ),
            "Windows necesita espacio libre para actualizaciones, el archivo de paginación y temporales; por debajo del 10 % todo va más lento y las actualizaciones pueden fallar. Analiza la unidad y revisa las propuestas de limpieza y los archivos más grandes.",
        ),
        (Lang::En, StorageFinding::LowFreeSpace { root, free, total, .. }) => t(
            format!("Low free space on {root}"),
            format!("{} left of {} ({}).", format_bytes(lang, *free), format_bytes(lang, *total), share(*free, *total)),
            "Windows needs free space for updates, the page file and temporary files; below 10% everything slows down and updates may fail. Analyse the drive and review the cleanup proposals and the largest files.",
        ),
        (Lang::Es, StorageFinding::SystemOnHdd { root }) => t(
            "Windows está en un disco duro mecánico".to_owned(),
            format!("La unidad {root} es un HDD."),
            "Es la mejora más notable posible: con un SSD (incluso SATA) Windows y los programas arrancan varias veces más rápido. El disco se puede clonar sin reinstalar.",
        ),
        (Lang::En, StorageFinding::SystemOnHdd { root }) => t(
            "Windows runs from a mechanical hard disk".to_owned(),
            format!("Drive {root} is an HDD."),
            "This is the most noticeable upgrade possible: with an SSD (even SATA) Windows and programs start several times faster. The disk can be cloned without reinstalling.",
        ),
        (Lang::Es, StorageFinding::GamesOnHdd { path, size, ssd_available }) => t(
            "Juegos en un disco duro mecánico".to_owned(),
            format!("{path} ocupa {}.", format_bytes(lang, *size)),
            if *ssd_available {
                "Tienes un SSD en este equipo: mueve ahí los juegos que más uses (Steam y Epic permiten mover la carpeta del juego sin volver a descargarlo). Cargarán mucho más rápido y habrá menos tirones."
            } else {
                "Los juegos en HDD tardan más en cargar y pueden dar tirones al cargar zonas nuevas. Un SSD para los juegos más usados es una mejora muy notable."
            },
        ),
        (Lang::En, StorageFinding::GamesOnHdd { path, size, ssd_available }) => t(
            "Games on a mechanical hard disk".to_owned(),
            format!("{path} takes {}.", format_bytes(lang, *size)),
            if *ssd_available {
                "This computer has an SSD: move the games you play most there (Steam and Epic can move a game folder without downloading it again). They will load much faster and stutter less."
            } else {
                "Games on an HDD load slower and may stutter when new areas load. An SSD for your most-played games is a very noticeable upgrade."
            },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_use_local_thousands_separator() {
        assert_eq!(format_count(Lang::Es, 0), "0");
        assert_eq!(format_count(Lang::Es, 999), "999");
        assert_eq!(format_count(Lang::Es, 1_234_567), "1.234.567");
        assert_eq!(format_count(Lang::En, 12_345), "12,345");
    }

    #[test]
    fn every_category_has_distinct_texts() {
        for k in CleanupKind::ALL {
            let (es_t, es_d) = cleanup_text(Lang::Es, k);
            let (en_t, en_d) = cleanup_text(Lang::En, k);
            assert!(!es_t.is_empty() && !es_d.is_empty());
            assert_ne!(es_t, en_t);
            assert_ne!(es_d, en_d);
        }
    }
}
