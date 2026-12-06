# ARCHITECTURE — PC_Upgrade

> Diseño técnico. Se consulta por secciones. Las decisiones de fondo están en `DECISIONS.md`; las APIs concretas en `WINDOWS_APIS.md`; el formato de la base de conocimiento en `KNOWLEDGE_BASE.md`.

Índice: 1. Principios · 2. Workspace · 3. Backend y traits · 4. Hilos · 5. Flujo de datos · 6. Acciones y diario · 7. Broker elevado · 8. Datos locales · 9. i18n · 10. GUI · 11. Dependencias · 12. Pruebas

## 1. Principios
- **La UI nunca espera al sistema.** Toda llamada que pueda tardar más de ~1 ms se hace en otro hilo y vuelve por un canal.
- **Sin trabajo si no se mira.** El muestreo en vivo solo existe mientras su vista está abierta; GPU y red solo con su vista abierta.
- **Lectura y escritura separadas por tipos y por compilación.** Leer es una cosa (`*Source`), escribir otra (`Applier`, solo con la feature `apply`).
- **`core` no sabe nada de Windows**: se prueba entero con el backend simulado.

## 2. Workspace
```
PC_Upgrade/
├─ Cargo.toml              # [workspace], perfil release (LTO, codegen-units=1, strip, panic=abort)
└─ crates/
   ├─ core/                # modelos, acciones, riesgo, perfiles, diario, protocolo del broker. Sin dependencias de Windows.
   ├─ knowledge/           # base de conocimiento embebida (TOML → código Rust en build.rs). Depende de core.
   ├─ sys-windows/         # backend real (crate `windows`). Lectura siempre; escritura y broker tras `apply`.
   ├─ sys-fake/            # backend simulado en memoria (lectura + escritura) para tests y modo demo.
   └─ app/                 # binario `pc_upgrade.exe`: GUI eframe, i18n, orquestación de hilos, modo `--broker`.
```
- Nombres de paquete (ADR-015): `pcu-core`, `pcu-sys-windows`, `pcu-sys-fake`, `pcu-knowledge` (librerías `pcu_*`; `core` a secas chocaría con la librería estándar) y `pc_upgrade` (la app). `knowledge` se crea en la fase 5, cuando haya datos que cargar.
- Dependencias entre crates: `app → {core, knowledge, sys-windows, sys-fake}`, `sys-* → core`, `knowledge → core`. `core` no depende de ninguno.
- Feature `apply`: se declara en `app` y se propaga a `sys-windows/apply`. `sys-fake` siempre tiene escritura (es memoria). Sin `apply` el binario **no contiene** código de escritura real ni el modo broker.
- `sys-fake` entra en el binario final solo para el modo demo (`--demo`); si su peso importa, pasa a dev-dependency (medir en fase 2).

## 3. Backend y traits (en `core`)
Traits pequeños por dominio, para que cada vista dependa solo de lo que usa:

| Trait | Devuelve | Fase |
|---|---|---|
| `SystemInfoSource` | versión de Windows, CPU, RAM total, edición, portátil/sobremesa | 2-3 |
| `PerfSource` | `PerfSample` (CPU/RAM/disco por proceso + totales), opcional GPU/red | 3 |
| `VolumeSource` | unidades, espacio, tipo de disco (HDD/SATA SSD/NVMe) | 4 |
| `DirScanner` | árbol de tamaños (cancelable, con progreso) | 4 |
| `InventorySource` | inventarios de inicio, tareas y servicios (ADR-020) | 5 |
| `Applier` (`#[cfg(feature = "apply")]` en sys-windows) | `apply(&Action) -> Result<PriorState>`, `revert(&JournalEntry)` | 6 |

- `sys-windows` y `sys-fake` implementan todos. La app guarda un `Backend` (struct con `Box<dyn Trait + Send + Sync>` por dominio) elegido al arrancar (`--demo` → fake).
- Errores: un `enum SysError` en `core` (AccesoDenegado, NoEncontrado, NoSoportado, Cancelado, Otro(código Win32)). «Acceso denegado» no es un fallo: se muestra como «requiere administrador» junto al elemento.

## 4. Hilos

| Hilo | Vida | Qué hace |
|---|---|---|
| UI (principal) | siempre | eframe en modo reactivo: repinta solo con entrada del usuario o `request_repaint()` desde un hilo de trabajo. |
| Muestreador | mientras una vista en vivo esté abierta | Cada 1 s (ajustable 0,5–5 s): una llamada `NtQuerySystemInformation` para todos los procesos + contadores PDH. Calcula deltas y envía un `PerfSample` completo. Se para al cerrar la vista (bandera atómica + `park`/timeout). |
| Trabajos | por tarea | Inventarios, informes, escaneo de disco. Cada trabajo recibe un `CancelToken` (`Arc<AtomicBool>`) y un `Sender<Progress>`; devuelve un `Result` por canal. |
| Escaneo de disco | durante el escaneo | N hilos (≈ núcleos, máximo 8; 1-2 en HDD para no hacer *seek thrashing*) con cola de directorios compartida. Detalle en fase 4. |
| Cliente del broker | solo con `apply` y tras el primer UAC | Dueño exclusivo de la pipe; serializa peticiones y respuestas. |

- Canales: `std::sync::mpsc`. Para datos en vivo, la UI vacía el canal y se queda con el último (*latest wins*): nunca se acumulan muestras si la UI va lenta.
- Ningún `Mutex` compartido entre UI y trabajadores para datos grandes: los datos se **mueven** por el canal (sin copias ni bloqueos).
- Al cerrar la app: se activan todos los `CancelToken`, se espera a los hilos con un límite corto y se cierra el broker.

## 5. Flujo de datos
```
          ┌──────────────── app (proceso sin elevar, asInvoker) ────────────────┐
          │  UI (egui)  ──comandos──▶  Orquestador ──▶ hilos de trabajo/muestreo │
          │     ▲                         │                 │                    │
          │     └────── canales (muestras, progreso, resultados) ◀─┘             │
          │                               │                                      │
          │                    Backend (sys-windows | sys-fake)  ─ lectura ─▶ Windows
          │                               │                                      │
          │            [apply] Acción confirmada ──▶ Applier local (HKCU, archivos de usuario)
          │                               └──▶ Cliente broker ══ named pipe ══╗  │
          └──────────────────────────────────────────────────────────────────╫──┘
                                                                              ║
          ┌──────────── pc_upgrade.exe --broker (elevado, solo con apply) ────╨──┐
          │  valida acción tipada ─▶ Applier elevado (HKLM, servicios, tareas,  │
          │  restore point) ─▶ devuelve PriorState + resultado                  │
          └──────────────────────────────────────────────────────────────────────┘
```
- Las acciones que no necesitan administrador (HKCU, archivos del usuario, Papelera del usuario) se aplican en el propio proceso: **no** se pide UAC si no hace falta.
- La base de conocimiento se consulta en memoria (`&'static` datos), sin E/S.

## 6. Acciones y diario (en `core`)
- `enum Action` cerrado, una variante por operación: `SetServiceStartType { name, to }`, `SetTaskEnabled { path, enabled }`, `SetStartupApproved { location, name, enabled }`, `RecycleFiles { paths }`, `SetRegistryValue { key: KnownKey, value }` (solo claves de una lista cerrada `KnownKey`, nunca rutas libres), `SetPowerScheme { guid }`, `CreateRestorePoint { description }`…
- Cada acción expone: `risk()`, `reversibility()`, `needs_elevation()`, `describe(lang)`.
- Ciclo: `preview()` (lee el estado actual → `Diff`) → confirmación en la UI → `apply()` devuelve `PriorState` → diario → `revert()` usa `PriorState`.
- Diario: `%LOCALAPPDATA%\PC_Upgrade\journal\AAAA-MM.jsonl`, una línea por acción, con `batch_id`, hora, acción, estado anterior y resultado. Se escribe **antes** (intención) y **después** (resultado) de aplicar, para poder detectar lotes a medias tras un cierre inesperado.

## 7. Broker elevado (solo con `apply`; refina ADR-005, ver ADR-012)
1. La app (sin elevar) crea una named pipe con nombre aleatorio (128 bits), `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS` y DACL solo para el SID del usuario actual. **La app es el servidor**: un proceso elevado puede escribir a un objeto de integridad media, al revés no.
2. Lanza `pc_upgrade.exe --broker <pipe> <pid_padre>` con `ShellExecuteExW("runas")` → UAC. Guarda el PID del broker (`GetProcessId` del `hProcess`).
3. Al conectar, la app comprueba `GetNamedPipeClientProcessId == PID del broker`; el broker comprueba `GetNamedPipeServerProcessId == pid_padre` y que la ruta de imagen del padre es la suya. Si algo no cuadra, ambos cierran.
4. Protocolo: mensajes con longitud prefijada, JSON (`serde_json`), con versión del exe en el saludo. El broker solo deserializa `Action` (lista cerrada) y valida cada campo (nombres de servicio existentes, claves `KnownKey`, rutas dentro de ubicaciones permitidas).
5. El broker espera al proceso padre (`OpenProcess(SYNCHRONIZE)` + espera) y termina si muere. No tiene ventana ni lee nada más.

## 8. Datos locales (ADR-006)
`%LOCALAPPDATA%\PC_Upgrade\`: `settings.json` (idioma, tema, intervalo de muestreo, perfil), `journal\`, `reports\` (solo si el usuario guarda ahí). Nada en el registro. El exe sigue siendo portable: borrar esa carpeta deja el sistema limpio.

## 9. i18n (ADR-010)
- Tablas propias en `app/src/i18n/`: un `struct Strings { field: &'static str, … }` y dos `static` (`ES`, `EN`). Si falta un texto en un idioma, **no compila**.
- Textos con parámetros: funciones pequeñas (`fn freed(lang, bytes) -> String`) en lugar de plantillas en tiempo de ejecución.
- Idioma inicial: `GetUserDefaultUILanguage` (español si el idioma primario es `es`, si no inglés); cambiable en ajustes.
- Los textos largos de la base de conocimiento viven en la propia base (campos `es`/`en`), no en las tablas de la UI.

## 10. GUI (ADR-002, ADR-011)
- `eframe` sin features por defecto: `glow`, `default_fonts`, `accesskit`. Renderer: `glow` (medido en la fase 2, ADR-017); fallback `wgpu` opcional con la feature `renderer-wgpu`.
- Navegación lateral por secciones: Resumen · Rendimiento · Discos · Inicio y tareas · Servicios · Optimizar · Historial · Ajustes.
- Tablas grandes (procesos, archivos) con filas virtualizadas (`ScrollArea::show_rows`): solo se dibuja lo visible.
- Treemap y gráficas dibujados con el `Painter` de egui (sin crates de gráficos).
- Indicador permanente del modo: «Solo lectura», «Simulación» o «Aplicar cambios», y si hay sesión elevada.

## 11. Dependencias previstas
Pocas y compatibles con GPL-3.0. Toda nueva dependencia se justifica en el commit.

| Crate | Para qué | Notas |
|---|---|---|
| `eframe`/`egui` | GUI | `default-features = false` |
| `windows` | Win32 + COM (Task Scheduler, IFileOperation, WMI, DXGI) | solo los módulos usados |
| `serde`, `serde_json` | settings, diario, informes, protocolo del broker | |
| `toml` (solo build-dependency de `knowledge`) | leer la base de conocimiento al compilar | no entra en el exe |

Descartadas por ahora: `sysinfo` (hace más llamadas por proceso que una lectura directa), `wmi` (arrastra más de lo que necesitamos para 2-3 consultas), `rayon`/`crossbeam` (std basta; se reevalúa en la fase 4 midiendo), crates de i18n (ADR-010).

## 12. Pruebas
- `core`: tests unitarios puros (acciones, diffs, diario, reglas de perfiles).
- `sys-fake`: escenarios (equipo con poca RAM, varios antivirus, HDD lleno…) que alimentan los tests de detectores.
- `sys-windows`: tests de **solo lectura** marcados `#[ignore]` por defecto si tardan; nunca escriben.
- Barrera `apply` (fase 2): test que analiza la tabla de importaciones del exe compilado **sin** `apply` y falla si aparece alguna API de escritura de una lista negra (`RegSetValueExW`, `ChangeServiceConfigW`, `ControlService`, `SHEmptyRecycleBinW`, `SRSetRestorePointW`, `ShellExecuteExW`…). La lista se ajusta en la fase 2 según lo que importen `std` y `eframe` por sí mismos (p. ej. `DeleteFileW` puede venir de `std`); por eso, además, el código de escritura vive en módulos `#[cfg(feature = "apply")]`.
