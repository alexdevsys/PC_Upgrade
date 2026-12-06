# PLAN — PC_Upgrade

> Documento vivo. Se actualiza al cerrar cada fase o bloque. Lo justo para retomar en una sesión nueva.

## Estado actual
- **Fase actual:** 1 cerrada → siguiente: **Fase 2**.
- **Siguiente paso:** en una sesión nueva, «Lee CLAUDE.md, docs/PLAN.md y docs/DECISIONS.md y haz la fase 2». Para la fase 2 basta con leer además `ARCHITECTURE.md` §2, §3, §9-§12.
- **Documentos técnicos:** `ARCHITECTURE.md` (diseño), `WINDOWS_APIS.md` (APIs por función), `KNOWLEDGE_BASE.md` (formato), `LEGACY_REVIEW.md` (scripts antiguos). Todos se leen por secciones.
- **Puntos marcados [verificar]** en `WINDOWS_APIS.md` y ADR-011: confirmarlos con código en su fase antes de depender de ellos.
- **Bloqueos:** ninguno.

## Fases

Leyenda: ☐ pendiente · ◐ en curso · ☑ hecha. Ninguna fase modifica el sistema del usuario salvo la 8, y solo con permiso explícito.

### ☑ Fase 0 — Arranque y gobierno
- ☑ Repo git conectado a `github.com/alexdevsys/PC_Upgrade` (rama `main`).
- ☑ `CLAUDE.md`, `docs/PLAN.md`, `docs/DECISIONS.md`, `docs/SAFETY.md`, `docs/WORKFLOW.md`.
- ☑ README (EN/ES), LICENSE (GPL-3.0), `.gitignore` (excluye `legacy_scripts/`).
- La CI se añade en la fase 2, junto con el primer `Cargo.toml` (evita una CI que falle sin código).

### ☑ Fase 1 — Investigación, arquitectura y revisión de scripts (solo lectura)
- ☑ `docs/LEGACY_REVIEW.md`: análisis estático (sin ejecutar) de los 8 elementos de `legacy_scripts/` y de los ajustes de WinUtil. Reglas derivadas en su §7.
- ☑ `docs/ARCHITECTURE.md`: workspace, traits, hilos, flujo de datos, acciones/diario, broker, i18n, GUI, dependencias, pruebas.
- ☑ `docs/WINDOWS_APIS.md`: mapa de APIs por función, con permisos y coste.
- ☑ `docs/KNOWLEDGE_BASE.md`: formato TOML compilado a `static` (ADR-013).
- ☑ Renderer (ADR-011: `glow`, medida final en fase 2) e i18n (ADR-010: tablas propias). Además ADR-012 (sentido de la pipe del broker) y ADR-014 (acceso a Windows).
- Hecha sin subagentes ni búsquedas web: solo se consultaron versiones y features en crates.io (`eframe` 0.38 ya usa `wgpu` por defecto).

### ☐ Fase 2 — Esqueleto
- ☐ Workspace Cargo (ver ADR-002) con perfil release optimizado (LTO, `codegen-units=1`, `panic=abort` donde proceda, `strip`).
- ☐ Ventana eframe mínima: navegación por secciones, tema claro/oscuro, i18n es/en.
- ☐ Backend simulado (`fake`) y backend Windows solo lectura detrás de un trait.
- ☐ Feature `apply` desactivada por defecto; test que verifica que sin ella no hay rutas de escritura.
- ☐ `scripts/verify.ps1` (fmt, clippy `-D warnings`, tests) + CI en `windows-latest` que ejecuta lo mismo.
- ☐ Medir línea base: tamaño del exe, RAM en reposo, tiempo de arranque, con las tres variantes de renderer de ADR-011, en un solo script.
- ☐ Test de la barrera `apply` sobre la tabla de importaciones del exe (ARCHITECTURE §12).

### ☐ Fase 3 — Diagnóstico y monitorización
- ☐ Muestreo de procesos en un hilo de fondo (una llamada al sistema por muestra, no una por proceso).
- ☐ CPU, RAM (working set / privada / commit), IO de disco, GPU (solo con la vista abierta), red (si hay elevación).
- ☐ Agrupación por aplicación (árbol de procesos + ejecutable + editor).
- ☐ Detectores: varios antivirus, overlays, navegador con exceso de procesos/extensiones, servicios pesados, poca RAM libre, disco al 100 %.
- ☐ Exportar informe (Markdown/JSON) sin datos personales innecesarios.

### ☐ Fase 4 — Analizador de discos
- ☐ Escaneo paralelo con `FindFirstFileExW` (LARGE_FETCH, info básica) **o** `GetFileInformationByHandleEx` por directorio (da también el tamaño en disco): medir ambos (WINDOWS_APIS §12). Sin seguir junctions/symlinks, sin congelar la UI, cancelable, menos hilos en HDD.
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
