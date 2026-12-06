# PLAN — PC_Upgrade

> Documento vivo. Se actualiza al cerrar cada fase o bloque. Lo justo para retomar en una sesión nueva.

## Estado actual
- **Fase actual:** 5 cerrada (pendiente de revisión del usuario: probar las vistas Inicio y Servicios con `--demo` y en real) → siguiente: **Fase 6**.
- **Siguiente paso:** en una sesión nueva, «Lee CLAUDE.md, docs/PLAN.md y docs/DECISIONS.md y haz la fase 6». Para la fase 6 basta con leer además `SAFETY.md`, `ARCHITECTURE.md` §6-§8 y `WINDOWS_APIS.md` §13-§17.
- **Código:** `crates/{core,knowledge,sys-windows,sys-fake,app}` (ADR-015, ADR-020). Verificación: `scripts/verify.ps1` (`-Quick` para el ciclo interno). Medidas: `scripts/measure-baseline.ps1`.
- **Documentos técnicos:** `ARCHITECTURE.md` (diseño), `WINDOWS_APIS.md` (APIs por función), `KNOWLEDGE_BASE.md` (formato), `LEGACY_REVIEW.md` (scripts antiguos). Todos se leen por secciones.
- **Puntos marcados [verificar]** en `WINDOWS_APIS.md`: confirmarlos con código en su fase antes de depender de ellos (el de ADR-011 ya está resuelto en ADR-017).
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

### ☑ Fase 2 — Esqueleto
- ☑ Workspace Cargo (ADR-015): edición 2024, Rust fijado en `rust-toolchain.toml`, release con LTO fat, `codegen-units=1`, `panic=abort`, `strip`; CRT estático y manifiesto `asInvoker` embebido.
- ☑ Ventana eframe: barra superior con indicador de modo («Solo lectura»/«Datos simulados»), navegación por las 8 secciones (las futuras indican su fase), tema sistema/claro/oscuro, i18n es/en (ADR-010). Resumen del equipo leído en un hilo de trabajo (la UI nunca espera).
- ☑ Backend tras traits (`SystemInfoSource` en `core`): `sys-fake` (escenarios, `--demo`) y `sys-windows` (solo lectura: registro con `RegGetValueW`, memoria, CPU, batería).
- ☑ Feature `apply` desactivada por defecto (en `app`, se propaga a `sys-windows`); `Mode::available` nunca ofrece «Aplicar» sin ella.
- ☑ `scripts/verify.ps1` (fmt, clippy `-D warnings` y tests en ambas variantes + clippy de glow+wgpu) y CI en `windows-latest` que ejecuta el mismo script. **La CI aún no se ha ejecutado**: se verá con el primer push.
- ☑ Línea base medida con un solo script (ADR-017): glow 5,3 MB / 57 MB WS / 0 CPU en reposo; se queda `glow`.
- ☑ Barrera `apply` sobre la tabla de importaciones del exe, con control positivo y test de CRT estático (ADR-016).
- No se ha escrito nada fuera del repo: sin persistencia de ajustes todavía (idioma y tema se eligen en cada ejecución; se guardarán en `%LOCALAPPDATA%` cuando exista el diario, fase 6).

### ☑ Fase 3 — Diagnóstico y monitorización
- ☑ Muestreo en un hilo que solo vive con la vista Rendimiento abierta: una llamada `NtQuerySystemInformation` por muestra + PDH (inglés) + `GetSystemTimes`/`GetIfTable2`. Intervalo 0,5–5 s, «latest wins». Coste medido: ~5,6 ms por muestra con 224 procesos (+1 ms con GPU); la primera, en frío, ~2 s por leer los recursos de versión (ADR-018).
- ☑ CPU, RAM (conjunto privado / conjunto de trabajo / confirmada, listas en espera/modificada/libre, lecturas de página), E/S por proceso, tiempo activo por disco, GPU por proceso (casilla, apagada por defecto) y red **total** sin admin. Red por proceso: pendiente (necesita ETW elevado, tras la fase 6).
- ☑ Agrupación por aplicación (`core::group`): carpeta de instalación + árbol de procesos + editor; `svchost` nombrado por sus servicios; componentes de Windows aparte.
- ☑ Detectores (`core::diagnose`, umbrales en un solo módulo): varios antivirus (WMI SecurityCenter2), overlays y navegadores (tabla provisional `core::known`, se migra a la base de conocimiento en la fase 5), extensiones (solo se cuentan carpetas), servicios pesados (CPU media móvil), poca RAM real (disponible baja **y** paginación), disco al 100 % sostenido.
- ☑ Informe Markdown/JSON con diálogo nativo «Guardar como»: sin rutas, usuario, nombre del equipo ni PID (test que lo vigila).
- Sin verificar a mano: el aspecto de la UI (no se pudo controlar el exe portable con computer-use). Exe release: 5,72 MB (+0,4 MB).

### ☑ Fase 4 — Analizador de discos
- ☑ Motor de escaneo en `core::scan` (paralelo, pila LIFO compartida, cancelable, progreso por atómicos; 2 hilos en HDD, ≤8 en SSD) sobre un trait `DirLister` de un solo directorio. Medidos A (`FindFirstFileExW`) y B (`GetFileInformationByHandleEx`): se queda **B** (ADR-019). No sigue reparse points; hard links contados una vez (por File ID); rutas `\?\`.
- ☑ Vista Discos: unidades con tipo y uso, árbol virtualizado (carpetas + archivos mayores + «otros archivos»), 100 archivos más grandes, treemap de dos niveles (squarified, `core::treemap`) con zoom por clic, conmutador tamaño lógico / en disco.
- ☑ Categorías (`core::disk::classify`, reglas en una tabla): temporales de usuario y Windows, cachés de navegadores, sombreadores y apps, Windows Update, Optimización de distribución, volcados, informes de errores, Windows.old, Papelera e instaladores en Descargas. Solo **propuestas**, con riesgo y explicación; nada se borra.
- ☑ Tipo de unidad (HDD / SSD SATA / NVMe / otros) por IOCTL sin admin. Avisos: poco espacio libre, Windows en HDD, bibliotecas de juegos ≥5 GB en HDD (sugiere el SSD si lo hay).
- ☐ (Opcional) lectura de la MFT: aplazada, necesita el broker elevado (fase 6+). Las carpetas sin acceso se cuentan y se indican.
- Sin verificar a mano: el aspecto de la vista (computer-use no puede controlar el exe portable). Exe release: 5,96 MB (+0,24 MB).

### ☑ Fase 5 — Inventario: inicio, tareas, servicios y procesos (solo lectura)
- ☑ Tipos en `core::inventory` (puros y probados: `StartupApproved`, ejecutable desde la línea de comandos, plantillas de servicios por usuario, dependientes calculados al revés) y un solo trait `InventorySource` (ADR-020).
- ☑ Backend real sin admin: `Run`/`RunOnce` (HKCU, HKLM 64 y 32 bits), directivas `Run`, carpetas Inicio con `.lnk` resueltos por `IShellLinkW` (sin seguir el destino), `Winlogon` solo si difiere de lo normal; estado de `StartupApproved`. Tareas por COM (incluidas ocultas, acciones, desencadenadores, cuenta, privilegios, última/próxima ejecución). Servicios con tipo de inicio (retrasado y desencadenado), descripción resuelta, binario, cuenta y dependencias. Medido en el equipo de desarrollo: inicio ~20 ms, 166 tareas ~0,4 s, 307 servicios ~0,15 s; nada denegado.
- ☑ Base de conocimiento `pcu-knowledge` (ADR-013): TOML validado en `build.rs` → `static`. 24 servicios, 15 procesos, 15 tareas, 10 entradas de inicio, todas con fuentes. El perfil conservador nunca desactiva nada y lo de riesgo alto es «mantener» en todos (test). Lo que no está se muestra como «Desconocido», sin recomendación.
- ☑ `core::known` ya no tiene tabla: los detectores reciben `pcu_knowledge::known_process`, que exige el editor esperado (Chrome, Edge, Firefox, Game Bar, Steam, NVIDIA).
- ☑ Vistas Inicio (programas + tareas programadas, filtros «solo de terceros» y «solo al arrancar») y Servicios (todos / en ejecución / automáticos / de terceros / con ficha), con búsqueda, selector de perfil (solo cambia la recomendación mostrada) y panel de detalle con la ficha. Simulado: datos de ejemplo conocidos y desconocidos.
- ☐ `cleanup.toml`: las categorías de limpieza siguen en `core::disk` (fase 4); se migran con el motor de limpieza (fase 7).
- ☐ Condiciones `no-printer`/`no-bluetooth`/`hdd-system` aún no se detectan: se tratan como desconocidas (la recomendación queda en «mantener»).
- Sin verificar a mano: el aspecto de las vistas (computer-use no puede abrir el exe portable) y las URL de las fuentes (escritas sin comprobarlas en la web; revisar antes de la release). Exe release: 6,48 MB (+0,52 MB).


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
- ☐ Renderer `glow` en VM sin aceleración 3D y por Escritorio remoto; si falla, activar el fallback `wgpu` (ADR-017). Revisar la RAM en reposo con la app completa.
- ☐ **Prueba real**: plan escrito para el usuario (qué, riesgo, cómo revertir), punto de restauración previo y **permiso explícito**.

### ☐ Fase 9 — Documentación y release
- ☐ Guía de usuario EN/ES, capturas.
- ☐ Release v0.1.0: `.exe` portable en GitHub Releases con checksum SHA-256.
