//! Texts of the detector findings. One exhaustive `match` per language: a new
//! `Finding` variant without text is a compile error (ADR-010).

use pcu_core::diagnose::Finding;

use super::{Lang, format_bytes, format_percent};

/// Title, what was observed, and what the user can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingText {
    pub title: String,
    pub detail: String,
    pub advice: String,
}

pub fn finding_text(lang: Lang, f: &Finding) -> FindingText {
    match lang {
        Lang::Es => es(f),
        Lang::En => en(f),
    }
}

fn t(title: impl Into<String>, detail: impl Into<String>, advice: impl Into<String>) -> FindingText {
    FindingText { title: title.into(), detail: detail.into(), advice: advice.into() }
}

fn ext_es(n: Option<usize>) -> String {
    n.map_or_else(String::new, |n| format!(" y {n} extensiones instaladas"))
}

fn ext_en(n: Option<usize>) -> String {
    n.map_or_else(String::new, |n| format!(" and {n} installed extensions"))
}

fn es(f: &Finding) -> FindingText {
    let l = Lang::Es;
    match f {
        Finding::MultipleAntivirus { active } => t(
            "Varios antivirus activos a la vez",
            format!("Seguridad de Windows informa de {} antivirus activos: {}.", active.len(), active.join(", ")),
            "Dos antivirus en tiempo real compiten por cada archivo que se abre: más uso de disco y CPU, y a veces bloqueos. Deja solo uno (Microsoft Defender se desactiva solo al instalar otro; si no lo hizo, revisa la configuración del otro antivirus).",
        ),
        Finding::OverlaysRunning { products } => t(
            "Superposiciones (overlays) en ejecución",
            format!("En ejecución: {}.", products.join(", ")),
            "Cada superposición se inyecta en los juegos y consume CPU, RAM y a veces FPS. Mantén solo la que uses y desactiva el resto desde su propia configuración.",
        ),
        Finding::BrowserHeavy { browser, processes, memory, extensions } => t(
            format!("{browser} usa muchos recursos"),
            format!("{processes} procesos y {} de memoria{}.", format_bytes(l, *memory), ext_es(*extensions)),
            "Cierra pestañas que no uses, revisa las extensiones (cada una puede añadir procesos) y desactiva «Seguir ejecutando aplicaciones en segundo plano» si no lo necesitas.",
        ),
        Finding::HeavyService { name, cpu_percent, memory } => t(
            format!("Servicio con consumo alto: {name}"),
            format!("CPU media {} y {} de memoria.", format_percent(l, *cpu_percent), format_bytes(l, *memory)),
            "Puede ser una tarea puntual (indexado, actualizaciones, análisis). Si se mantiene, la sección Servicios (fase 5) explicará qué hace y si conviene cambiar su inicio.",
        ),
        Finding::LowMemory { available, total, hard_faults_per_sec, paging } => {
            let detail = format!(
                "Disponible {} de {}; {:.0} páginas por segundo leídas del disco.",
                format_bytes(l, *available),
                format_bytes(l, *total),
                hard_faults_per_sec
            );
            if *paging {
                t(
                    "Falta memoria RAM",
                    detail,
                    "Windows está usando el disco como memoria y eso ralentiza todo. Cierra programas que no uses; si pasa a menudo, ampliar la RAM es la mejora más efectiva. Los «limpiadores de RAM» no ayudan.",
                )
            } else {
                t(
                    "Memoria disponible baja",
                    detail,
                    "Aún no hay paginación a disco relevante. Vigila qué aplicaciones usan más memoria en la pestaña Aplicaciones.",
                )
            }
        }
        Finding::DiskSaturated { disk, active_percent, top_app } => t(
            format!("Disco al {} de forma sostenida", format_percent(l, *active_percent)),
            match top_app {
                Some(app) => format!("Disco {disk}. Aplicación con más E/S: {app}."),
                None => format!("Disco {disk}."),
            },
            "Con el disco saturado todo responde lento. Si es un disco duro (HDD), pasar a un SSD es la mejora más notable. Revisa también la aplicación indicada (sincronización, indexado, antivirus).",
        ),
    }
}

fn en(f: &Finding) -> FindingText {
    let l = Lang::En;
    match f {
        Finding::MultipleAntivirus { active } => t(
            "Several antivirus products active at once",
            format!("Windows Security reports {} active antivirus products: {}.", active.len(), active.join(", ")),
            "Two real-time antivirus products compete for every file that is opened: more disk and CPU use, sometimes hangs. Keep only one (Microsoft Defender turns itself off when another is installed; if it did not, check the other product's settings).",
        ),
        Finding::OverlaysRunning { products } => t(
            "Overlays running",
            format!("Running: {}.", products.join(", ")),
            "Each overlay hooks into games and costs CPU, RAM and sometimes FPS. Keep only the one you use and turn the rest off in their own settings.",
        ),
        Finding::BrowserHeavy { browser, processes, memory, extensions } => t(
            format!("{browser} is using a lot of resources"),
            format!("{processes} processes and {} of memory{}.", format_bytes(l, *memory), ext_en(*extensions)),
            "Close tabs you do not use, review extensions (each can add processes) and turn off \"Continue running background apps\" if you do not need it.",
        ),
        Finding::HeavyService { name, cpu_percent, memory } => t(
            format!("Service with high usage: {name}"),
            format!("Average CPU {} and {} of memory.", format_percent(l, *cpu_percent), format_bytes(l, *memory)),
            "It may be a one-off task (indexing, updates, scans). If it persists, the Services section (phase 5) will explain what it does and whether to change how it starts.",
        ),
        Finding::LowMemory { available, total, hard_faults_per_sec, paging } => {
            let detail = format!(
                "{} available of {}; {:.0} pages per second read from disk.",
                format_bytes(l, *available),
                format_bytes(l, *total),
                hard_faults_per_sec
            );
            if *paging {
                t(
                    "Not enough RAM",
                    detail,
                    "Windows is using the disk as memory, which slows everything down. Close programs you do not use; if it happens often, more RAM is the most effective upgrade. \"RAM cleaners\" do not help.",
                )
            } else {
                t(
                    "Low available memory",
                    detail,
                    "No significant paging to disk yet. Check which applications use the most memory in the Applications tab.",
                )
            }
        }
        Finding::DiskSaturated { disk, active_percent, top_app } => t(
            format!("Disk at {} for a sustained time", format_percent(l, *active_percent)),
            match top_app {
                Some(app) => format!("Disk {disk}. Application with the most I/O: {app}."),
                None => format!("Disk {disk}."),
            },
            "With the disk saturated everything responds slowly. On a hard disk (HDD), moving to an SSD is the biggest improvement. Also check the application shown (sync, indexing, antivirus).",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_finding_has_text_in_both_languages() {
        let all = [
            Finding::MultipleAntivirus { active: vec!["A".into(), "B".into()] },
            Finding::OverlaysRunning { products: vec!["Steam Overlay"] },
            Finding::BrowserHeavy { browser: "Google Chrome", processes: 30, memory: 1 << 31, extensions: Some(20) },
            Finding::HeavyService { name: "SysMain".into(), cpu_percent: 15.0, memory: 1 << 20 },
            Finding::LowMemory { available: 1 << 28, total: 1 << 32, hard_faults_per_sec: 300.0, paging: true },
            Finding::DiskSaturated { disk: "0 C:".into(), active_percent: 100.0, top_app: None },
        ];
        for f in &all {
            let (es, en) = (finding_text(Lang::Es, f), finding_text(Lang::En, f));
            for x in [&es, &en] {
                assert!(!x.title.is_empty() && !x.detail.is_empty() && !x.advice.is_empty());
            }
            assert_ne!(es.title, en.title);
        }
    }
}
