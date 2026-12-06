# PLAN — PC_Upgrade

> Documento vivo. Se actualiza al cerrar cada fase o bloque. Lo justo para retomar en una sesión nueva.

## Estado actual
- **Fase actual:** 7 cerrada (pendiente de revisión del usuario: con `--demo`, sección Optimizar: cambiar de perfil, ver recomendaciones, marcar/desmarcar, «definitivo» en una caché, añadir a Cambios, simular y aplicar; la caché de Chrome debe salir «en uso») → siguiente: **Fase 8**.
- **Siguiente paso:** en una sesión nueva, «Lee CLAUDE.md, docs/PLAN.md y docs/DECISIONS.md y haz la fase 8». Para la fase 8 basta con leer además ADR-005/012/021/022, `SAFETY.md` y `WORKFLOW.md` (subagente de revisión).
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
- ☑ `cleanup.toml`: creado en la fase 7 con el motor de limpieza (ADR-022); las reglas de clasificación del escaneo siguen en `core::disk`.
- ☐ Condiciones `no-printer`/`no-bluetooth`/`hdd-system` aún no se detectan: se tratan como desconocidas (la recomendación queda en «mantener»).
- Sin verificar a mano: el aspecto de las vistas (computer-use no puede abrir el exe portable) y las URL de las fuentes (escritas sin comprobarlas en la web; revisar antes de la release). Exe release: 6,48 MB (+0,52 MB).


### ☑ Fase 6 — Motor de acciones, diario, deshacer y elevación
- ☑ `core::action` (ADR-021): `enum Action` cerrado (tipo de inicio de servicio, tarea activada, entrada de inicio activada, valor DWORD de la lista cerrada `KnownKey`, plan de energía) con riesgo, reversibilidad, necesidad de admin y validación de cada campo. El backend solo lee y escribe el `State` del sujeto: aplicar = leer estado anterior + escribir destino; revertir = volver a escribir el anterior.
- ☑ `core::batch`: vista previa (`StateReader`, en todo `Backend`, también sin `apply`), lote validado de antemano, punto de restauración primero (si falla, no se aplica nada), parada en el primer fallo, «sin cambios» si ya estaba así. Revertir solo reescribe si el sujeto sigue como lo dejó la acción; si cambió después, se deja y se informa.
- ☑ `core::journal`: JSON Lines mensual en `%LOCALAPPDATA%\PC_Upgrade\journal\`, intención antes y resultado después (detecta lotes interrumpidos), líneas corruptas ignoradas y contadas. La carpeta solo se crea al aplicar; la demo usa un diario en memoria.
- ☑ `core::broker`: protocolo con longitud prefijada + JSON, saludo con versión, solo `Request` cerrado; el broker valida cada acción y **rechaza las que no necesitan admin**. Probado de extremo a extremo con tuberías anónimas.
- ☑ `sys-fake`: escritura en memoria; Inicio y Servicios reflejan lo aplicado. `sys-windows`: lectura de estado real (siempre) y, solo con `apply`, escrituras (`ChangeServiceConfig*W`, `put_Enabled`, `StartupApproved`, `RegSetValueExW`/`RegDeleteValueW`, `PowerSetActiveScheme`, `SRSetRestorePointW`) y broker (pipe con DACL del usuario, `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, PID cruzados, imagen del padre, `SECURITY_IDENTIFICATION`, muerte con el padre). `ElevationRouter`: lo que no necesita admin se aplica sin elevar; lo demás va al broker, que se lanza con UAC la primera vez.
- ☑ App: sección **Cambios** (antes «Historial»): selector de modo, cambios pendientes con «ahora → después», riesgo y escudo de admin, punto de restauración (marcado por defecto), confirmación con casilla extra si hay riesgo alto, resultado por paso, «Revertir lo aplicado» e historial con revertir por cambio o por lote. Botones «Preparar cambio» en el detalle de Inicio y Servicios (no en modo solo lectura). Insignia «Administrador» cuando hay sesión elevada. `--broker` solo existe con `apply`.
- ☑ Barrera `apply`: añadidas `RegCreateKeyExW`, `RegCreateKeyW` y `ConnectNamedPipe` a la lista negra; sigue en verde.
- ☐ Sin probar contra el sistema real (por diseño): escrituras, UAC, broker y punto de restauración. Se prueban en la fase 8 con permiso explícito. Puntos [verificar] en ADR-021.
- ☑ `RecycleFiles` → hecho en la fase 7 como `CleanFolder` (ADR-022).
- Sin verificar a mano: el aspecto de la sección Cambios y de los botones. Exe release: 6,84 MB (+0,36 MB, `serde_json`); con `apply`: 6,98 MB.

### ☑ Fase 7 — Perfiles, optimizaciones y motor de limpieza
- ☑ Perfiles Conservador / Equilibrado / Gaming construidos con acciones (`pcu_knowledge::plan`, puro y probado): inicio, servicios y tareas solo si el perfil recomienda un cambio y el elemento no está ya así; nunca instancias por usuario de servicios ni nada desconocido. Ajustes (`tweaks.toml`: Game Bar, plan de alto rendimiento solo en sobremesa, efectos visuales, historial de actividad, datos de diagnóstico) y limpiezas siempre listados: los recomendados marcados, el resto opcionales. Cada fila: ahora → después, riesgo, reversibilidad, escudo de admin y la ficha (qué es, impacto, cómo deshacer).
- ☑ Recomendaciones (`core::advice`): por qué no hay «liberar RAM», no tocar el archivo de paginación, poca RAM (< 7 GiB utilizables) o justa para jugar (< 15 GiB en perfil Gaming), muchos programas de inicio (> 10), poco espacio / Windows en HDD (reutiliza la fase 4), Sensor de almacenamiento y bibliotecas de juegos en HDD (comprobación barata de carpetas conocidas por unidad, sin escanear).
- ☑ Motor de limpieza (ADR-022): `cleanup.toml` (14 ubicaciones con fuentes), acción `CleanFolder { id, admin, permanent }` (solo viaja el id; la ubicación sale de la base embebida), reglas fijas en `core::cleanup` (lista permitida por carpeta conocida, solo contenido, sin seguir reparse points, antigüedad mínima, patrones, procesos dueños abiertos → «en uso»). Usuario: Papelera con `IFileOperation` (o definitivo si la entrada lo permite y el usuario lo marca). Sistema (broker): borrado por handle comprobando la ruta final, siempre definitivo. El paso guarda lo que quedó (archivos en uso) y nunca se ofrece «revertir».
- ☑ Integrado de `LEGACY_REVIEW.md`: GameDVR, plan de energía (sobremesa), efectos visuales, historial de actividad y nivel de diagnóstico (como privacidad, opcionales), servicios a manual solo desde la base, limpieza de temporales/cachés con las reglas del §7; sin limpiadores de RAM, Prefetch ni desactivar el Sensor de almacenamiento (se recomienda activarlo).
- ☑ Sección **Optimizar** (ya no es marcador de posición): selector de perfil, recomendaciones por área y plan con casillas; «Añadir los marcados a Cambios» lleva a la sección Cambios (en modo solo lectura se explica cómo cambiar de modo). Cambios avisa cuando hay limpiezas no reversibles, también en la confirmación.
- ☐ `core::disk::classify` (reglas del escaneo, todas las cuentas y cualquier unidad) sigue en código: clasifica para mostrar; `cleanup.toml` define lo que se puede limpiar. Sin botón de limpieza en la vista Discos (se hace desde Optimizar).
- ☐ Fuera por ahora: vaciar la Papelera, `Windows.old`, caché de Windows Update y Optimización de distribución (necesitan parar servicios o APIs propias), hibernación (`hiberfil.sys`) e inicio diferido.
- ☐ Sin probar contra el sistema real (por diseño): `IFileOperation`, el borrado por handle en el broker y si los archivos en uso se saltan sin abortar el lote. Fase 8, con permiso. Las URL de las fuentes nuevas, como las de la fase 5, están sin comprobar en la web.
- Sin verificar a mano: el aspecto de la sección Optimizar. Exe release (sin `apply`): 6,65 MB, menos que los 6,84 MB anotados en la fase 6 sin causa clara; revisar la medida en la fase 8 con `measure-baseline.ps1`.

### ☐ Fase 8 — Endurecimiento y primera prueba real
- ☐ Revisión de seguridad independiente (subagente acotado en Sonnet).
- ☐ Casos límite: sin permisos, rutas largas, discos desconectados, idiomas del sistema, Windows 10 vs 11.
- ☐ Renderer `glow` en VM sin aceleración 3D y por Escritorio remoto; si falla, activar el fallback `wgpu` (ADR-017). Revisar la RAM en reposo con la app completa.
- ☐ **Prueba real**: plan escrito para el usuario (qué, riesgo, cómo revertir), punto de restauración previo y **permiso explícito**.

### ☐ Fase 9 — Documentación y release
- ☐ Guía de usuario EN/ES, capturas.
- ☐ Release v0.1.0: `.exe` portable en GitHub Releases con checksum SHA-256.
