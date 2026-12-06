# DECISIONS — PC_Upgrade

> Registro de decisiones (ADR-lite). Solo se añaden entradas; si una decisión cambia, se crea otra que la sustituye y se marca la antigua como «Sustituida por ADR-N».
> Formato: contexto · decisión · alternativas · consecuencias.

---

## ADR-001 — Lenguaje: Rust · Aceptada (2026-12-06)
- **Contexto:** se pide máximo rendimiento, bajo consumo, `.exe` portable y acceso profundo a Windows.
- **Decisión:** Rust estable (1.100 instalado), crate oficial `windows` (windows-rs) para las APIs de Win32/COM/WMI.
- **Alternativas:** C#/.NET (nativo de Windows, pero más pesado y sin SDK instalado); Python/PowerShell (lentos para escanear discos y difíciles de empaquetar ligeros).
- **Consecuencias:** binario único, sin runtime. Más esfuerzo de desarrollo en las partes COM (Task Scheduler) y ETW.

## ADR-002 — Interfaz: escritorio con egui/eframe · Aceptada (2026-12-06) · Renderer: ver ADR-011
- **Contexto:** el usuario quiere una app de escritorio ejecutable como `.exe`, lo más optimizada posible.
- **Decisión:** `eframe`/`egui` en modo reactivo (solo repinta con eventos o cuando una vista con datos en vivo lo pide, p. ej. 1 Hz). Renderer `glow` (OpenGL) por defecto; se medirá frente a `wgpu` en la fase 2.
- **Alternativas:** Tauri (WebView2: ~80-150 MB de RAM, pesado para este objetivo); iced (bueno, pero tablas/árboles menos maduros y binario mayor con wgpu); Slint (ligero, pero vistas de árbol limitadas).
- **Consecuencias:** RAM esperada ~20-40 MB, un solo exe, dibujo propio fácil (treemap del disco, gráficas). Aspecto no nativo de Windows. Riesgo: OpenGL en máquinas virtuales o drivers antiguos → mitigación con fallback a evaluar en fase 2.
- **Estructura prevista del workspace** (se concreta en ARCHITECTURE.md): `core` (modelos, acciones, diario, sin dependencias de Windows), `sys-windows` (backend real), `sys-fake` (backend simulado para tests), `knowledge` (base de conocimiento embebida), `app` (GUI y binario).

## ADR-003 — Licencia: GPL-3.0 · Aceptada (2026-12-06)
- **Contexto:** proyecto open source para que lo use quien quiera, sin ánimo de lucro.
- **Decisión:** GNU GPL v3.0 (misma familia que hellzerg/optimizer).
- **Alternativas:** MIT/Apache-2.0 (más permisivas, pero permitirían redistribuir versiones cerradas; en el mundo de los «optimizadores» es habitual reempaquetar con adware).
- **Consecuencias:** cualquier versión modificada que se distribuya debe publicar su código. Las dependencias deben ser compatibles con GPL-3.0 (MIT/Apache/BSD/Zlib lo son).

## ADR-004 — Modelo de seguridad: solo lectura por defecto y feature `apply` · Aceptada (2026-12-06)
- **Contexto:** reglas inquebrantables: nada se modifica sin confirmación explícita, y el PC de desarrollo no se toca.
- **Decisión:** todo cambio es una acción tipada (vista previa → confirmación → aplicar → diario → revertir). Tres modos: `read-only`, `dry-run`, `apply`. El código que escribe en el sistema solo se compila con la feature de Cargo `apply`, **desactivada en desarrollo**. Detalle en `SAFETY.md`.
- **Consecuencias:** las compilaciones de desarrollo no pueden modificar el sistema aunque haya un fallo. La release activa `apply` explícitamente.

## ADR-005 — Elevación: broker elevado bajo demanda, una vez por ejecución · Aceptada (2026-12-06) · Refinada por ADR-012 (sentido de la pipe)
- **Contexto:** el usuario quiere que los permisos de administrador se pidan solo para acciones concretas y, aceptados una vez, no se vuelvan a pedir hasta cerrar el programa.
- **Decisión:** la app se ejecuta siempre sin elevar (`asInvoker`). La primera vez que una acción confirmada necesita permisos, se lanza el mismo exe en modo broker con `ShellExecuteExW("runas")` → UAC. El broker vive hasta que se cierra la app y se comunica por una *named pipe* con ACL restringida al usuario actual y nombre aleatorio. Verifica que el cliente es su proceso padre, solo acepta **acciones tipadas de una lista cerrada** (nunca comandos o rutas arbitrarias) y termina si el padre muere.
- **Alternativas:** reiniciar toda la app elevada (pierde estado y deja toda la GUI con privilegios: más superficie de ataque); pedir UAC en cada acción (molesto, contrario a lo pedido).
- **Consecuencias:** un solo aviso de UAC por ejecución. El broker es la pieza más sensible: tendrá revisión de seguridad propia en la fase 8.

## ADR-006 — Privacidad: sin telemetría ni red · Aceptada (2026-12-06)
- **Decisión:** la app no hace ninguna conexión de red (sin telemetría, sin comprobación de actualizaciones automática). Datos locales en `%LOCALAPPDATA%\PC_Upgrade\` (ajustes, diario, informes). Los informes exportados los guarda el usuario donde quiera.
- **Consecuencias:** las actualizaciones son manuales desde GitHub Releases. La base de conocimiento va embebida en el exe.

## ADR-007 — Idiomas · Aceptada (2026-12-06)
- **Decisión:** UI en español e inglés (según el idioma del sistema, cambiable en ajustes). Código y comentarios en inglés. Documentos internos (`docs/`) en español. README en inglés con versión en español.
- **Pendiente (fase 1):** elegir mecanismo de i18n (crate ligero o tablas propias embebidas). → Resuelto en ADR-010.

## ADR-008 — `legacy_scripts/` fuera del repositorio · Aceptada (2026-12-06)
- **Contexto:** contiene scripts y notas personales del usuario y binarios de terceros (RAMMap de Sysinternals, ReduceMemory), cuya licencia no permite redistribuirlos.
- **Decisión:** la carpeta está en `.gitignore`. Su evaluación se publica en `docs/LEGACY_REVIEW.md` sin copiar contenido personal. Nunca se ejecutan sus scripts.

## ADR-009 — Identidad pública y forma de trabajar · Aceptada (2026-12-06)
- **Decisión:** repo `alexdevsys/PC_Upgrade`, rama `main`, commits como `alexdevsys <alexdevsys@users.noreply.github.com>` (no expone el email personal). Fijado antes del primer push para no tener que reescribir el historial.
- Una sesión por fase, partiendo de PLAN/DECISIONS; verificación agrupada antes de cada push (ver `WORKFLOW.md`).

## ADR-010 — i18n con tablas propias embebidas · Aceptada (2026-12-06)
- **Contexto:** ADR-007 dejó pendiente el mecanismo. Solo dos idiomas, binario mínimo, cero coste en ejecución.
- **Decisión:** un `struct Strings` con un campo `&'static str` por texto y dos `static` (`ES`, `EN`) en `app/src/i18n/`. Textos con parámetros como funciones pequeñas. Idioma inicial por `GetUserDefaultUILanguage`. Los textos largos de la base de conocimiento van en la propia base (campos `es`/`en`).
- **Alternativas:** `rust-i18n` 4.x (YAML → código, cómodo, pero búsquedas por clave de texto: una clave que falta solo se detecta en ejecución, y arrastra dependencias de compilación); `fluent` (potente para plurales y género, pero runtime y parser en el exe: excesivo para dos idiomas).
- **Consecuencias:** un texto que falta en un idioma es un error de compilación. Añadir un tercer idioma = añadir otro `static` (el compilador señala todo lo que falta). Sin pluralización automática: se resuelve a mano en las pocas funciones que la necesiten.

## ADR-011 — Renderer: `glow` por defecto, decisión final con medidas en la fase 2 · Aceptada (2026-12-06) · Resuelta en ADR-017
- **Contexto:** ADR-002 dejó el renderer por confirmar. En `eframe` 0.38 la feature por defecto pasó a ser **`wgpu`** (antes era `glow`), así que hay que desactivar las features por defecto para usar `glow`.
- **Decisión:** `eframe = { default-features = false, features = ["glow", "default_fonts", "accesskit"] }`. En la fase 2 se compilan tres variantes (solo glow, solo wgpu, ambas con fallback en ejecución) y se mide con **un solo script**: tamaño del exe, RAM en reposo, tiempo hasta la primera ventana. Criterio: se queda `glow` salvo que no arranque en algún escenario de prueba (VM sin aceleración 3D, sesión de Escritorio remoto); en ese caso se añade `wgpu` (DX12, con adaptador WARP de software) **solo como fallback**, si su coste es aceptable (orientativo: ≤ +4 MB de exe y ≤ +15 MB de RAM) [verificar si eframe ya hace el fallback automáticamente cuando ambas features están activas].
- **Alternativas:** `wgpu` por defecto (más robusto con drivers modernos y con fallback de software, pero exe y RAM mayores y arranque más lento por la inicialización del backend).
- **Consecuencias:** se desactivan también `links`, `clipboard` y `system_fonts` salvo que la UI los necesite (menos código e importaciones; ver la prueba de la barrera `apply` en ARCHITECTURE §12).

## ADR-012 — Broker: la app sin elevar es el servidor de la pipe · Aceptada (2026-12-06) · Refina ADR-005
- **Contexto:** ADR-005 decía que el broker verifica que el cliente es su padre. Pero un objeto creado por un proceso elevado lleva etiqueta de integridad alta y un proceso de integridad media no puede escribir en él (*no-write-up*).
- **Decisión:** la app (integridad media) crea la pipe (nombre aleatorio de 128 bits, `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, DACL del usuario actual) y lanza el broker con el nombre y su PID. Verificación mutua: la app comprueba `GetNamedPipeClientProcessId` = PID del broker que acaba de lanzar; el broker comprueba `GetNamedPipeServerProcessId` = PID del padre y que la imagen del padre es su mismo exe. `FILE_FLAG_FIRST_PIPE_INSTANCE` impide que otro proceso se adelante creando una pipe con el mismo nombre. Detalle en ARCHITECTURE §7.
- **Consecuencias:** el resto de ADR-005 sigue igual (un UAC por ejecución, lista cerrada de acciones, el broker muere con el padre). Se revisa en la fase 8.

## ADR-013 — Base de conocimiento en TOML compilada a datos `static` · Aceptada (2026-12-06)
- **Contexto:** la base debe ir dentro del exe (ADR-006), ser fácil de revisar y de ampliar por otras personas y no costar nada en ejecución.
- **Decisión:** archivos `crates/knowledge/data/*.toml`; `build.rs` los valida (campos obligatorios, ambos idiomas, ids únicos, al menos una fuente) y genera arrays `static` ordenados. `toml` solo como build-dependency. Formato en `KNOWLEDGE_BASE.md`.
- **Alternativas:** JSON/RON embebido y parseado al arrancar (parser en el exe y coste de arranque); escribir los datos directamente en Rust (sin dependencias, pero mucho más incómodo de revisar y contribuir).
- **Consecuencias:** errores de contenido = errores de compilación. Las entradas de procesos pueden exigir editor (`match.publisher`) para que un ejecutable con nombre suplantado no herede una ficha de confianza.

## ADR-014 — Acceso a Windows: crate `windows` y fuentes de datos directas · Aceptada (2026-12-06)
- **Decisión:** solo el crate `windows` (con los módulos justos) en `sys-windows`, también para COM (Task Scheduler, `IFileOperation`, DXGI, WMI puntual). Procesos con **una** llamada `NtQuerySystemInformation(SystemProcessInformation)` por muestra; contadores del sistema (memoria por listas, disco activo, GPU) con PDH usando nombres en inglés (`PdhAddEnglishCounterW`); WMI solo donde no hay alternativa (SecurityCenter2, restauración del sistema). Mapa completo en `WINDOWS_APIS.md`.
- **Alternativas:** `sysinfo` (cómodo, pero más llamadas por proceso y menos datos de los que necesitamos); `windows-sys` (más ligero de compilar, pero sin COM: obligaría a mezclar los dos crates); crate `wmi` (serde y más código para 2-3 consultas).
- **Consecuencias:** más código propio en `sys-windows`, a cambio de menos llamadas al sistema y menos dependencias. `NtQuerySystemInformation` es API semi-documentada pero estable desde hace décadas; si fallara se cae a ToolHelp + consultas por proceso.

## ADR-015 — Estructura real del workspace y del build · Aceptada (2026-12-06) · Concreta ADR-002
- **Decisión:**
  - Paquetes `pcu-core`, `pcu-sys-windows`, `pcu-sys-fake` y `pc_upgrade` (un crate llamado `core` chocaría con la librería estándar). `pcu-knowledge` se crea en la fase 5, cuando tenga datos.
  - Edición 2024, resolver 3, Rust **fijado** en `rust-toolchain.toml` (1.100.1, con rustfmt y clippy): local y CI usan el mismo compilador, así `clippy -D warnings` no cambia de criterio por sorpresa. Subirlo es un commit explícito.
  - Perfil release: `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`. En dev, las dependencias van con `opt-level = 2` (la GUI es usable al desarrollar).
  - **CRT estático** (`.cargo/config.toml`, `+crt-static`): sin él, el exe dependía de `vcruntime140.dll` (Visual C++ Redistributable), que no está garantizado en un Windows limpio. Un test lo vigila.
  - **Manifiesto** embebido con el propio enlazador MSVC (`/MANIFEST:EMBED /MANIFESTINPUT`, en `app/build.rs`): `asInvoker`, DPI PerMonitorV2, rutas largas. Sin `winres`/`embed-resource` ni compilador de recursos.
  - `Backend` guarda `Arc<dyn Trait>` (no `Box`): los hilos de trabajo clonan la fuente que necesitan sin bloquear a la UI.
- **Consecuencias:** el exe es portable de verdad (solo DLL del sistema). Añadir icono al exe más adelante sí exigirá un recurso `.rc` (fase 9).

## ADR-016 — Barrera `apply` verificada sobre la tabla de importaciones · Aceptada (2026-12-06)
- **Decisión:** `crates/app/tests/apply_barrier.rs` lee la tabla de importaciones (normal y *delay-load*) del `pc_upgrade.exe` que compila cargo para el test, con un lector PE32+ propio (~150 líneas, sin dependencias), y falla si una compilación **sin** `apply` importa una API de escritura de la lista negra (registro, servicios, papelera, `ShellExecuteExW`, restauración, privilegios, energía, apagado, `CreateNamedPipeW`…). Un control positivo comprueba que el lector ve las APIs de lectura reales (`RegGetValueW`…), para que la barrera no pase «en vacío». Otro test exige que no haya dependencia del CRT dinámico.
- **Ajuste de la lista:** `TerminateProcess` no puede estar: lo importa el CRT estático para `abort`. `DeleteFileW`/`MoveFileExW` tampoco (los trae `std`).
- **Límites conocidos:** no ve escrituras por COM (Task Scheduler, `IFileOperation`) ni funciones resueltas con `GetProcAddress`. Por eso el código de escritura sigue además en módulos `#[cfg(feature = "apply")]` y se revisa a mano (fase 8).

## ADR-017 — Renderer: se queda `glow`; `wgpu` solo como fallback opcional · Aceptada (2026-12-06) · Cierra ADR-011
- **Medida** (`scripts/measure-baseline.ps1`, release, 5 arranques por variante, medianas; Windows 10 22H2 de desarrollo):

  | Variante | Exe | Hasta ventana pintada | Working set | Privada | CPU en reposo (5 s) |
  |---|---|---|---|---|---|
  | glow | 5,30 MB | 31 ms | 56,9 MB | 83,6 MB | 0 ms |
  | wgpu | 9,55 MB | 32 ms | 141,3 MB | 379,9 MB | 0 ms |
  | glow + fallback wgpu | 9,74 MB | 30 ms | 60,4 MB | 86,4 MB | 0 ms |

  Arranque en caliente; el primero en frío tarda 0,4-0,7 s en todas. eframe muestra la ventana tras el primer frame, así que «ventana visible» = primer frame pintado.
- **[verificado]** eframe 0.38 **no** hace fallback automático: con las dos features elige `wgpu` por defecto y, si falla, devuelve error. El fallback lo hace nuestro `main.rs` (prueba `glow`; si falla al crear el contexto OpenGL, relanza con `wgpu` en el mismo hilo, posible porque eframe reutiliza el event loop con `run_and_return`).
- **Decisión:** la release usa solo `glow`. `wgpu` cuesta +4,3 MB de exe y +84 MB de RAM (+296 MB privada), muy por encima del umbral de ADR-011. La variante con fallback (+4,4 MB de exe, misma RAM que glow cuando OpenGL funciona) queda **implementada y compilada en `verify.ps1`** (feature `renderer-wgpu`), pero no se distribuye mientras no haya un caso real en el que `glow` no arranque.
- **Pendiente (fase 8):** probar `glow` en una VM sin aceleración 3D y por Escritorio remoto. Si falla en alguno, se activa el fallback en la release.
- **Nota sobre RAM:** 57 MB de working set es más que lo previsto en ADR-002 (20-40 MB). La mayor parte es del driver OpenGL al crear el contexto; se revisará con la app ya completa (fase 8), no ahora.

## ADR-018 — Monitorización: contadores crudos en el backend, cálculo en `core` · Aceptada (2026-12-06)
- **Decisión:**
  - Los backends devuelven contadores **acumulados** (`RawSnapshot`); `core::perf::PerfTracker` calcula las tasas. CPU por proceso = Δ(kernel+user) / Δ(kernel+user del sistema), sin depender del reloj ni del nº de núcleos. Un PID reutilizado se detecta por la hora de creación.
  - `PerfSource::open` → `PerfProbe` con estado (búfer reutilizado, cachés de ruta por (PID, creación) y de recursos de versión por ruta, consulta PDH). El simulado usa tiempo simulado (1 s por muestra): tasas deterministas.
  - `SYSTEM_PROCESS_INFORMATION` completo definido en el propio crate (el de `windows` solo trae la parte documentada), con `assert` de tamaño (256 B en x64) y comprobación de límites de cada registro y cadena.
  - GPU **desactivada por defecto** (casilla en la vista): la expansión del comodín `GPU Engine(*)` es lo más caro. Uso por proceso = motor más ocupado tras sumar por tipo (criterio del Administrador de tareas).
  - Red: solo total de adaptadores físicos (`GetIfTable2`, sin interfaces de filtro). La red por proceso necesita ETW elevado: se aplaza hasta tener broker (fase 6+).
  - Antivirus por WMI `SecurityCenter2` (no por procesos: Defender en modo pasivo sigue ejecutándose y daría falsos positivos). Extensiones: solo se cuentan carpetas/archivos, no se lee ningún dato de navegación.
  - Detectores en `core::diagnose`, puros y con los umbrales juntos (`thresholds`). Las condiciones «sostenidas» exigen ≥10 puntos y el 80 % de los últimos 15. El historial se reinicia al reabrir la vista.
  - Exportar informe: `GetSaveFileNameW` (comdlg32, sin crates) en un hilo de trabajo y `std::fs::write` a la ruta que elige el usuario. Es un archivo del usuario, no estado del sistema: no va tras la feature `apply`.
- **Alternativas:** `sysinfo` (descartado en ADR-014); calcular tasas en el backend (duplicaría la lógica en el simulado y no se podría probar sin Windows); `rfd` para el diálogo (dependencias extra).
- **Consecuencias:** coste medido ~5,6 ms por muestra (224 procesos; +1 ms con GPU). La primera muestra en frío tarda ~2 s (recursos de versión de todos los ejecutables); ocurre en el hilo de fondo y la vista muestra «Midiendo…». La tabla `core::known` es provisional: la sustituye la base de conocimiento (fase 5), que además comprobará el editor.

## ADR-019 — Escaneo de disco: enumeración por handle, motor en `core` · Aceptada (2026-12-06)
- **Medida** (release, `measure_listers` en `sys-windows`, 8 hilos, NVMe, solo lectura; ronda fría y dos en caliente):

  | Carpeta | Archivos | A `FindFirstFileExW` (frío / caliente) | B `GetFileInformationByHandleEx` (frío / caliente) |
  |---|---|---|---|
  | `C:\Windows` | 221 k | 6,7 s / 3,7 s | 3,5 s / 3,4 s |
  | perfil de usuario | 979 k | 16,1 s / 7,6 s | 6,7 s / 6,8-7,5 s |

- **Decisión:** se usa **B** (`FileIdExtdDirectoryInfo` en lotes de 64 KiB; si el sistema de archivos no lo admite, `FileFullDirectoryInfo` sin ids). Igual o más rápida y, además, da el tamaño en disco y el File ID: en `C:\Windows` evita contar dos veces 29 608 hard links (6,6 GB de WinSxS). A queda en el código solo para repetir la medida.
- **Diseño:** el backend solo lista **un** directorio (`DirLister`); paralelismo, cancelación, progreso, árbol, clasificación y propuestas viven en `core` y se prueban con el backend simulado. Memoria acotada: cada carpeta es un nodo, pero solo se guardan por nombre los 16 archivos mayores de cada una (el resto se suma) y un top 100 global. Hard links: conjunto de File IDs en 16 fragmentos con `Mutex`, solo durante el escaneo.
- **Tipo de unidad:** `IOCTL_STORAGE_QUERY_PROPERTY` sobre `\.\X:` abierto con acceso 0 (seek penalty → HDD; bus NVMe/SATA). Verificado en el equipo de desarrollo: NVMe, HDD y SSD SATA detectados bien.
- **Alternativas:** MFT (`FSCTL_ENUM_USN_DATA`): más rápida, pero exige administrador y solo NTFS; se reconsidera con el broker (fase 6+).
- **Consecuencias:** `CreateFileW`, `DeviceIoControl` y `GetFileInformationByHandleEx` se usan solo con acceso de lectura/consulta; no están en la lista negra de la barrera `apply`. Las categorías son propuestas: el borrado (con vista previa y deshacer) es trabajo de la fase 7 sobre el motor de acciones de la fase 6.

## ADR-020 — Inventario de inicio, tareas y servicios; base de conocimiento real · Aceptada (2026-12-06) · Concreta ADR-013 y ARCHITECTURE §3
- **Decisión:**
  - Un solo trait `InventorySource` (`startup_items`, `scheduled_tasks`, `services`) en lugar de los tres previstos en ARCHITECTURE §3: los tres se leen en la misma vista y por el mismo backend; separarlos solo añadía campos a `Backend`. Cada lista es `Listing<T>` (elementos + nº de ubicaciones sin acceso, que se muestran como «requiere administrador»).
  - Inicio: se lee el estado de `StartupApproved` (byte 0 impar = desactivado; coherente con lo que se ve en el equipo de desarrollo). `RunOnce`, directivas y `Winlogon` son **solo informativos** (`display_only`); `Winlogon` solo aparece si difiere de `explorer.exe`/`userinit.exe,`. Los `.lnk` se resuelven con `IShellLinkW::GetPath(SLGP_RAWPATH)` sin `Resolve` (no toca el destino).
  - Servicios: dependientes calculados en `core` a partir de las dependencias de todos (evita ~300 `EnumDependentServicesW`). Las instancias por usuario (`_xxxxx`) usan la ficha de su plantilla.
  - Tareas: COM en un hilo de trabajo (MTA); recorrido recursivo con `TASK_ENUM_HIDDEN`; las fechas OLE anteriores a 2000 se tratan como «nunca».
  - Base de conocimiento (`pcu-knowledge`): `build.rs` con `toml` (solo build-dependency) rechaza claves desconocidas, ids repetidos, coincidencias repetidas, recomendaciones no válidas para el tipo, URLs que no sean https y fechas mal formadas. Cambios respecto a KNOWLEDGE_BASE.md: `note` es un campo común opcional (sustituye a `depends_note`); `default_start` es opcional y solo se rellena cuando el valor de fábrica es seguro; `match.publisher` es un fragmento en minúsculas que el `CompanyName` debe contener.
  - Condiciones: un dato de la máquina desconocido **nunca** cumple una condición, así que la recomendación queda en «mantener». Hoy solo se conocen portátil/sobremesa y Windows 10/11.
  - Detectores: `core::known` pierde su tabla; `DiagnosticContext` recibe un `KnownLookup` (`pcu_knowledge::known_process`), que aplica la comprobación de editor. Limitación conocida: el `CompanyName` no está firmado; la comprobación de firma Authenticode queda para la fase 8.
- **Medida** (equipo de desarrollo, release, sin admin): inicio 9-21 ms, 166 tareas 0,35-0,40 s, 307 servicios 0,13-0,16 s. Exe 6,48 MB (+0,52 MB: textos de la base, COM del Programador de tareas y shell).
- **Consecuencias:** nuevas APIs solo de lectura (`RegOpenKeyExW`, `RegEnumValueW`, `OpenServiceW`, `QueryServiceConfig*W`, `SHGetKnownFolderPath`, `SHLoadIndirectString`, Task Scheduler e `IShellLinkW` por COM); la barrera `apply` sigue en verde. Las escrituras por COM (`put_Enabled`) no las ve la barrera: irán en módulos `#[cfg(feature = "apply")]` (fase 6-7). `cleanup.toml` se aplaza a la fase 7.

## ADR-021 — Motor de acciones: estado del sujeto, diario JSONL y broker con lista cerrada · Aceptada (2026-12-06) · Concreta ADR-004, ADR-005, ADR-012 y ARCHITECTURE §6-§7
- **Contexto:** fase 6: aplicar y revertir cambios de forma segura sin tocar el equipo de desarrollo.
- **Decisión:**
  - Una acción nombra un **sujeto** y su estado destino; el backend solo implementa `read_state`/`write_state` (+ punto de restauración). Aplicar y revertir son genéricos en `core::batch`; el diario guarda el estado anterior tal cual (`State`), y un valor de registro ausente se guarda como `None` (revertir lo borra). Esto sustituye al `PriorState`/`revert(&JournalEntry)` por backend de ARCHITECTURE §3.
  - `Backend.actions: Arc<dyn StateReader>` (solo lectura, también sin `apply`); el `Applier` nunca entra en `Backend`. La app recibe un `Executor` (applier opcional + diario).
  - Acciones de esta fase: servicio (Automático/Retrasado/Manual/Deshabilitado; nunca controladores de arranque/sistema; «Manual» conserva los desencadenadores), tarea, entrada de inicio (solo ubicaciones editables; se escribe `StartupApproved` como el Administrador de tareas: `02`/`03` + FILETIME; revertir a «activado» escribe `02` en lugar de borrar el valor, equivalente para Windows), `KnownKey` (5 valores DWORD con rango permitido) y plan de energía (GUID validado). `RecycleFiles` se aplaza a la fase 7.
  - Riesgo mostrado = máximo entre el riesgo propio de la acción y el de la ficha de la base de conocimiento. Las tareas siempre van al broker (casi todas son del sistema o de instaladores elevados).
  - Lote: validación previa completa; punto de restauración antes (si falla o se cancela el UAC, no se aplica nada; si la protección está desactivada, se avisa y continúa); parada en el primer fallo. Revertir comprueba el estado actual: si ya no es el que dejó la acción, no lo toca («ha cambiado desde entonces»).
  - Diario: `AAAA-MM.jsonl` en `%LOCALAPPDATA%\PC_Upgrade\journal\` con `sync_data` tras cada línea; la carpeta solo se crea al escribir. `serde`/`serde_json` en `core` (previstas en ARCHITECTURE §11): +0,36 MB.
  - Modo demo: «Aplicar» disponible siempre, contra el estado en memoria de `sys-fake` y un diario en memoria; la sesión elevada también se simula. En el equipo real, «Aplicar» solo existe con `apply`.
  - Broker: además de ADR-012, el broker se conecta con `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` (la app no puede suplantar el token elevado), valida el nombre de la pipe (`pc_upgrade-` + 32 hex), rechaza las acciones que no necesitan admin, y tamaño de trama ≤ 64 KiB. La app espera la conexión con un vigilante: si el broker muere o tarda más de 180 s, se conecta él mismo a la pipe para desbloquear `ConnectNamedPipe` y la comprobación de PID lo rechaza. Si el proceso ya está elevado, no se lanza broker.
- **[verificar] en la fase 8 (con permiso):** que `SRSetRestorePointW` desde el broker crea el punto (¿hace falta `CoInitializeSecurity`?) y qué devuelve cuando Windows lo omite por haber otro en las últimas 24 h; que `ChangeServiceConfigW` en servicios protegidos devuelve acceso denegado (se informa, no se fuerza); el flujo UAC completo, incluido «No».
- **Alternativas:** un `revert` específico por backend (más código y más difícil de probar); diario en SQLite (dependencia pesada); broker que acepte también acciones sin admin (más superficie elevada sin necesidad).
- **Consecuencias:** todo el motor se prueba sin Windows (`core` + `sys-fake`, tuberías anónimas, carpetas temporales). Las escrituras reales solo se compilan con `apply` y no las ejecuta ningún test. Siguen sin verse en la barrera las escrituras por COM (`put_Enabled`): revisión manual en la fase 8.

## ADR-022 — Perfiles con acciones y motor de limpieza por id · Aceptada (2026-12-06) · Concreta ADR-021, KNOWLEDGE_BASE §3.5 y LEGACY_REVIEW §7
- **Contexto:** fase 7: perfiles hechos de acciones, recomendaciones y el motor de limpieza aplazado desde las fases 4-6. Borrar archivos no encaja en «estado anterior → destino» y, con el broker elevado, abre un riesgo clásico: un borrado por ruta en `Windows\Temp` (escribible por cualquier usuario) puede desviarse con una *junction* hacia otra carpeta.
- **Decisión:**
  - **Plan por perfil** en `pcu_knowledge::plan` (puro): solo propone; lo marcado va a la cola de Cambios y sigue el flujo de la fase 6. Ajustes nuevos en `tweaks.toml`, construidos solo con acciones de la lista cerrada (`KnownKey`, plan de energía); un ajuste con condiciones no conocidas no se ofrece (el plan de alto rendimiento exige sobremesa conocida). `Advice` gana `Apply` (ajustes) y `Propose` (limpieza); el perfil conservador solo puede proponer limpiezas.
  - **Recomendaciones** en `core::advice`, puras; textos en la UI. Bibliotecas de juegos: comprobación de existencia de carpetas conocidas por unidad (`VolumeSource::game_libraries`), sin escanear.
  - **Limpieza como acción:** `Action::CleanFolder { id, admin, permanent }`. Solo viaja el id; backend y broker resuelven la ubicación en la base embebida y comprueban que `admin` coincide con la entrada y que la ubicación pasa `core::cleanup::check_location` (lista permitida en `Windows` y `ProgramData`, denegada en zonas sensibles de `AppData`, comodín solo como segmento completo y nunca primero ni último). Estado `Files { files, bytes }`; destino = cero, así que «nada que limpiar» es «sin cambios». `Reversibility::Partial` (Papelera) o `None` (definitivo): el motor no comprueba `accepts(prior)` para ellas, el diario guarda `after` (lo que quedó, p. ej. en uso) y ni el historial ni «revertir lo aplicado» las ofrecen.
  - **Cómo se borra:** en ubicaciones de usuario, la app sin elevar usa `IFileOperation` con `FOFX_RECYCLEONDELETE` (o sin él si el usuario marca «definitivo» en una entrada `permanent-allowed`, solo cachés que se regeneran), en bloques de 256 para que un archivo en uso no detenga el resto. En ubicaciones del sistema (`needs_admin`, `delete_mode = "permanent"` obligatorio en `build.rs`), el broker abre cada archivo con `FILE_FLAG_OPEN_REPARSE_POINT`, comprueba con `GetFinalPathNameByHandleW` que sigue dentro de la carpeta (comparando con la ruta final de la propia carpeta) y lo borra por ese handle (`FileDispositionInfo`): sin Papelera, porque pasar por el shell elevado reabriría la ruta.
  - Procesos dueños (`owner_processes`) abiertos → `SysError::InUse` (nuevo, también en la pipe); la UI dice qué cerrar. Se leen con la misma `NtQuerySystemInformation` de la fase 3, sin recursos de versión.
  - La vista previa nunca dice «nada que limpiar» de una carpeta que no pudo listar: la carpeta raíz ilegible es `AccessDenied` («requiere administrador»).
- **Barrera `apply`:** se añade `SHCreateItemFromParsingName`. `SetFileInformationByHandle` no puede estar: la importa `std`. `IFileOperation` es COM y no se ve (como `put_Enabled`); el código va en `apply::clean`, revisión manual en la fase 8.
- **[verificar] en la fase 8 (con permiso):** que `IFileOperation` con `FOF_NOERRORUI` salta los archivos en uso sin abortar el bloque entero y qué devuelve `PerformOperations`; que la Papelera funciona en unidades sin ella (USB) o la desactiva; que el borrado por handle en el broker rechaza una junction creada a propósito en una carpeta temporal de prueba; que el broker de otra cuenta de administrador (UAC con credenciales) no cambia a quién pertenecen los archivos borrados (no recicla, así que no aplica a la Papelera).
- **Alternativas:** acción con ruta libre validada por prefijo (más flexible, pero el broker aceptaría rutas: descartado); reciclar también en el broker (la Papelera de la cuenta elevada y el riesgo de redirección); borrar carpetas enteras (contradice LEGACY_REVIEW §7.1); migrar también las reglas de clasificación del escaneo a TOML (clasifican cualquier perfil y unidad para mostrar, no para borrar: se quedan en `core::disk`).
- **Consecuencias:** la limpieza del sistema es irreversible y así se muestra («Definitivo», aviso en Cambios y en la confirmación). Lo no cubierto (Papelera, `Windows.old`, Windows Update, hibernación) se queda en recomendaciones o para más adelante.
