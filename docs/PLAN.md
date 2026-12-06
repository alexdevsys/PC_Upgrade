# PLAN — PC_Upgrade

> Documento vivo. Se actualiza al cerrar cada fase o bloque. Lo justo para retomar en una sesión nueva.

## Estado actual
- **Fase actual:** 0 cerrada → siguiente: **Fase 1**.
- **Siguiente paso:** en una sesión nueva, «Lee CLAUDE.md, docs/PLAN.md y docs/DECISIONS.md y haz la fase 1».
- **Bloqueos:** ninguno.

## Fases

Leyenda: ☐ pendiente · ◐ en curso · ☑ hecha. Ninguna fase modifica el sistema del usuario salvo la 8, y solo con permiso explícito.

### ☑ Fase 0 — Arranque y gobierno
- ☑ Repo git conectado a `github.com/alexdevsys/PC_Upgrade` (rama `main`).
- ☑ `CLAUDE.md`, `docs/PLAN.md`, `docs/DECISIONS.md`, `docs/SAFETY.md`, `docs/WORKFLOW.md`.
- ☑ README (EN/ES), LICENSE (GPL-3.0), `.gitignore` (excluye `legacy_scripts/`).
- La CI se añade en la fase 2, junto con el primer `Cargo.toml` (evita una CI que falle sin código).

### ☐ Fase 1 — Investigación, arquitectura y revisión de scripts (solo lectura)
- ☐ `docs/LEGACY_REVIEW.md`: análisis estático (sin ejecutar) de cada elemento de `legacy_scripts/`: qué hace, riesgo, veredicto (aprovechar / adaptar / descartar / obsoleto) y por qué.
- ☐ `docs/ARCHITECTURE.md`: crates, hilos, flujo de datos UI ↔ núcleo ↔ broker elevado, formato de la base de conocimiento.
- ☐ Mapa de APIs Windows por función (procesos/IO/GPU/red, servicios SCM, Task Scheduler COM, registro Run/RunOnce/StartupApproved, carpetas de inicio, tipo de disco, puntos de restauración, elevación).
- ☐ Formato de la base de conocimiento (servicios, procesos, tareas, carpetas limpiables): qué es, riesgo, valor recomendado por perfil, cómo revertir.
- ☐ Confirmar renderer de la GUI (glow vs wgpu) y crate de i18n → ADR.
- Investigación: máx. 2 subagentes en Sonnet, preguntas cerradas, ≤15 páginas y ≤1 500 palabras cada uno (ver WORKFLOW).

### ☐ Fase 2 — Esqueleto
- ☐ Workspace Cargo (ver ADR-002) con perfil release optimizado (LTO, `codegen-units=1`, `panic=abort` donde proceda, `strip`).
- ☐ Ventana eframe mínima: navegación por secciones, tema claro/oscuro, i18n es/en.
- ☐ Backend simulado (`fake`) y backend Windows solo lectura detrás de un trait.
- ☐ Feature `apply` desactivada por defecto; test que verifica que sin ella no hay rutas de escritura.
- ☐ `scripts/verify.ps1` (fmt, clippy `-D warnings`, tests) + CI en `windows-latest` que ejecuta lo mismo.
- ☐ Medir línea base: tamaño del exe, RAM en reposo, tiempo de arranque.

### ☐ Fase 3 — Diagnóstico y monitorización
- ☐ Muestreo de procesos en un hilo de fondo (una llamada al sistema por muestra, no una por proceso).
- ☐ CPU, RAM (working set / privada / commit), IO de disco, GPU (solo con la vista abierta), red (si hay elevación).
- ☐ Agrupación por aplicación (árbol de procesos + ejecutable + editor).
- ☐ Detectores: varios antivirus, overlays, navegador con exceso de procesos/extensiones, servicios pesados, poca RAM libre, disco al 100 %.
- ☐ Exportar informe (Markdown/JSON) sin datos personales innecesarios.

### ☐ Fase 4 — Analizador de discos
- ☐ Escaneo paralelo con `FindFirstFileExW` (LARGE_FETCH, info básica), sin seguir junctions/symlinks, sin congelar la UI, cancelable.
- ☐ Árbol de tamaños, top N archivos/carpetas, mapa (treemap), tamaño lógico vs en disco.
- ☐ Categorías detectadas: temporales, cachés de navegadores/apps, instaladores, volcados, Windows.old, etc. Solo **propuestas**.
- ☐ Tipo de unidad (HDD / SSD SATA / NVMe) y avisos (juegos o bibliotecas pesadas en HDD).
- ☐ (Opcional, con elevación) lectura de la MFT para escaneos ultrarrápidos.

### ☐ Fase 5 — Inventario: inicio, tareas, servicios y procesos (solo lectura)
- ☐ Programas de inicio (registro, carpetas, StartupApproved), tareas programadas (incluidas ocultas y de terceros), servicios con su tipo de inicio y dependencias.
- ☐ Base de conocimiento integrada: explicación, riesgo y recomendación por perfil para cada elemento conocido; los desconocidos se marcan como tales.

### ☐ Fase 6 — Motor de acciones, diario, deshacer y elevación
- ☐ Acciones tipadas con vista previa, estado anterior, aplicar y revertir (ver SAFETY).
- ☐ Diario en `%LOCALAPPDATA%\PC_Upgrade\journal\` y punto de restauración antes de cada lote.
- ☐ Broker elevado (ADR-005): se pide UAC una vez por ejecución, solo al primer uso.
- ☐ Todo probado contra el backend simulado y carpetas temporales. Ningún cambio real.

### ☐ Fase 7 — Perfiles y optimizaciones
- ☐ Perfiles Conservador / Equilibrado / Agresivo-Gaming construidos con acciones; cada una con impacto, riesgo y reversibilidad.
- ☐ Recomendaciones de memoria (sin «limpiadores de RAM»), almacenamiento y ubicación de bibliotecas/juegos.
- ☐ Integrar lo aprovechable de `LEGACY_REVIEW.md`.

### ☐ Fase 8 — Endurecimiento y primera prueba real
- ☐ Revisión de seguridad independiente (subagente acotado en Sonnet).
- ☐ Casos límite: sin permisos, rutas largas, discos desconectados, idiomas del sistema, Windows 10 vs 11.
- ☐ **Prueba real**: plan escrito para el usuario (qué, riesgo, cómo revertir), punto de restauración previo y **permiso explícito**.

### ☐ Fase 9 — Documentación y release
- ☐ Guía de usuario EN/ES, capturas.
- ☐ Release v0.1.0: `.exe` portable en GitHub Releases con checksum SHA-256.
