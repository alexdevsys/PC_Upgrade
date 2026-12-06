# KNOWLEDGE_BASE — formato de la base de conocimiento

> Qué sabe la app de cada servicio, proceso, tarea, entrada de inicio y carpeta limpiable. Va **embebida en el exe** (ADR-006, ADR-013). Se consulta por secciones.

## 1. Organización
```
crates/knowledge/
├─ data/
│  ├─ services.toml
│  ├─ processes.toml
│  ├─ tasks.toml
│  ├─ startup.toml
│  └─ cleanup.toml
├─ build.rs        # lee y valida los TOML y genera código Rust con datos `static`
└─ src/lib.rs      # include!(concat!(env!("OUT_DIR"), "/kb.rs")) + funciones de búsqueda
```
- **Se escribe en TOML** (fácil de revisar en un PR por cualquiera) y **se compila a datos `static`**: en ejecución no hay parser ni E/S; buscar es un `binary_search` sobre arrays ordenados.
- `build.rs` **falla la compilación** si: falta un campo obligatorio, falta el texto `es` o `en`, un `id` se repite, un enumerado no es válido, una regla de coincidencia está vacía o una entrada no tiene fuentes.
- Los tipos (`Risk`, `Profile`, `Recommendation`…) se definen en `core` y `build.rs` genera valores de esos tipos.

## 2. Campos comunes (todas las entradas)
| Campo | Tipo | Obligatorio | Descripción |
|---|---|---|---|
| `id` | texto `kebab-case` | sí | Único en todo el archivo. |
| `title.es` / `title.en` | texto | sí | Nombre legible. |
| `what.es` / `what.en` | texto | sí | Qué es, en una o dos frases sin jerga. |
| `impact.es` / `impact.en` | texto | sí | Qué cuesta (CPU, RAM, disco, arranque) y qué se pierde si se desactiva. |
| `risk` | `low` \| `medium` \| `high` | sí | Riesgo de actuar sobre ello (SAFETY §3). |
| `recommend` | tabla por perfil | sí | `conservative`, `balanced`, `gaming` → valor según el tipo (ver abajo). `keep` = no tocar. |
| `conditions` | lista | no | Cuándo aplica la recomendación: `laptop`, `desktop`, `no-printer`, `no-bluetooth`, `hdd-system`, `win10`, `win11`, `build>=N`… Si no se cumplen, la recomendación pasa a `keep`. |
| `revert.es` / `revert.en` | texto | sí | Cómo se deshace (la app lo hace sola desde el historial; esto es para que el usuario lo entienda). |
| `note.es` / `note.en` | texto | no | Nota adicional (en servicios: qué deja de funcionar, además de las dependencias que la app lee en vivo). |
| `sources` | lista de URLs | sí (≥1) | Preferentemente documentación de Microsoft o del fabricante. |
| `reviewed` | fecha `AAAA-MM-DD` | sí | Última revisión; la app puede marcar entradas con más de 2 años como «revisar». |

Lo que **no** está en la base se muestra como **«Desconocido»**: con sus datos (ruta, editor, firma) pero sin recomendación.

## 3. Por tipo

### 3.1 Servicios (`services.toml`)
| Campo | Descripción |
|---|---|
| `match.name` | Nombre corto del servicio (sin distinguir mayúsculas). Para servicios por usuario, el nombre de la plantilla (`CDPUserSvc`). |
| `default_start` | Tipo de inicio de fábrica por versión (`auto`, `auto-delayed`, `manual`, `manual-trigger`, `disabled`), para «restaurar valores de Windows». |
| `recommend.*` | `keep`, `manual`, `disabled`. |
| `default_start` | Opcional: solo cuando el valor de fábrica es seguro (ADR-020). |

### 3.2 Procesos (`processes.toml`)
| Campo | Descripción |
|---|---|
| `match.image` | Nombre del ejecutable (`OneDrive.exe`). |
| `match.publisher` | Opcional: fragmento en minúsculas que el `CompanyName` debe contener; si no coincide, la app **no** aplica la entrada (evita que un malware con el mismo nombre herede una ficha «de confianza»). |
| `category` | `antivirus`, `overlay`, `browser`, `launcher`, `updater`, `system`, `driver-tool`, `sync`, `rgb`… (alimenta los detectores de la fase 3). |
| `recommend.*` | `keep`, `close-when-gaming`, `disable-startup`, `review`. Nunca «matar» por perfil. |

### 3.3 Tareas programadas (`tasks.toml`)
| Campo | Descripción |
|---|---|
| `match.path` | Ruta completa o prefijo de carpeta con `*` final (`\Microsoft\Windows\Customer Experience Improvement Program\*`). |
| `recommend.*` | `keep`, `disabled`. |

### 3.4 Inicio (`startup.toml`)
| Campo | Descripción |
|---|---|
| `match.image` y/o `match.value_name` | Ejecutable de destino y/o nombre del valor `Run`. |
| `recommend.*` | `keep`, `disabled`, `delay` (si en el futuro se añade inicio diferido). |

### 3.5 Carpetas limpiables (`cleanup.toml`)
| Campo | Descripción |
|---|---|
| `location.folder` | Carpeta conocida (`LocalAppData`, `Temp`, `Windows`, `ProgramData`…) que se resuelve con `SHGetKnownFolderPath`, nunca con variables de entorno. |
| `location.subpath` | Ruta relativa (`FiveM\FiveM.app\data\server-cache`). |
| `include` / `exclude` | Patrones de nombre (por defecto `*`). |
| `min_age_hours` | No proponer archivos modificados hace menos de N horas (por defecto 24). |
| `owner_processes` | Si alguno está abierto, no se propone (`FiveM.exe`, `chrome.exe`…). |
| `needs_admin` | `true` para ubicaciones como `Windows\Temp`. |
| `regenerates` | `true` si la app lo vuelve a crear (caché). Se explica el coste: «el siguiente arranque tardará más / volverá a descargar». |
| `delete_mode` | `recycle` (por defecto), `permanent-allowed` (el usuario puede elegir borrado definitivo; solo cachés que se regeneran) o `permanent` (obligatorio para `needs_admin`: el broker borra por handle sin Papelera, ADR-022). |
| `kind` | Opcional: categoría del escaneo de la fase 4 (`user-temp`, `browser-cache`, `shader-cache`…). |
| `recommend.*` | `propose`, `skip`. El perfil conservador puede proponer limpiezas (van a la Papelera y no desactivan nada). |

### 3.6 Ajustes (`tweaks.toml`, fase 7)
| Campo | Descripción |
|---|---|
| `actions` | Lista de `{ registry = "<KnownKey en kebab-case>", value = N }` o `{ power_scheme = "<GUID>" }`. Solo la lista cerrada del motor de acciones. |
| `recommend.*` | `keep`, `apply`. Los que quedan en `keep` se ofrecen como opcionales. Si hay `conditions` y no se sabe que se cumplen, el ajuste no se ofrece. |

Reglas fijas del motor de limpieza (no configurables desde la base): solo se borra **contenido**, nunca la carpeta raíz; nunca se cambian propietarios ni ACL; se saltan reparse points; existe una lista de rutas protegidas en código (`Windows\Prefetch`, `System32`, perfiles de otros usuarios, `Documents`, `Desktop`…) que gana a cualquier entrada.

## 4. Ejemplos

```toml
# services.toml
[[service]]
id = "sysmain"
match.name = "SysMain"
title = { es = "SysMain (Superfetch)", en = "SysMain (Superfetch)" }
what = { es = "Precarga en RAM los programas que usas a menudo para que abran antes.", en = "Preloads frequently used programs into RAM so they start faster." }
impact = { es = "Usa RAM que de otro modo estaría libre (se libera al instante si hace falta). Puede generar mucho uso de disco en discos duros (HDD) justo tras el arranque.", en = "Uses otherwise free RAM (released instantly when needed). May cause heavy disk use on HDDs right after boot." }
risk = "low"
default_start = { win10 = "auto", win11 = "auto" }
recommend = { conservative = "keep", balanced = "keep", gaming = "keep" }
conditions = []
revert = { es = "Volver a poner el inicio en Automático.", en = "Set startup type back to Automatic." }
sources = ["https://learn.microsoft.com/windows-server/security/windows-services/security-guidelines-for-disabling-system-services-in-windows-server"]
reviewed = "2026-12-06"
# Nota: en equipos con el sistema en HDD y poca RAM se podrá añadir una variante con conditions = ["hdd-system"].

# cleanup.toml
[[cleanup]]
id = "fivem-server-cache"
title = { es = "Caché de servidores de FiveM", en = "FiveM server cache" }
what = { es = "Recursos descargados de los servidores de FiveM.", en = "Resources downloaded from FiveM servers." }
impact = { es = "Libera espacio; la próxima vez que entres a un servidor volverá a descargar lo necesario.", en = "Frees space; joining a server will download the needed files again." }
risk = "low"
location = { folder = "LocalAppData", subpath = "FiveM\\FiveM.app\\data\\server-cache" }
owner_processes = ["FiveM.exe"]
min_age_hours = 0
needs_admin = false
regenerates = true
delete_mode = "recycle"
recommend = { conservative = "propose", balanced = "propose", gaming = "propose" }
revert = { es = "Restaurar desde la Papelera, o dejar que FiveM lo vuelva a descargar.", en = "Restore from the Recycle Bin, or let FiveM download it again." }
sources = ["https://docs.fivem.net/"]
reviewed = "2026-12-06"
```
> Los ejemplos ilustran el formato; el contenido real (y sus fuentes) se redacta y revisa en la fase 5.

## 5. Mantenimiento
- Una entrada nueva = un PR que toca solo `data/*.toml`; `build.rs` valida el formato y la CI compila.
- Contenido conservador: ante la duda, `keep`. Las recomendaciones `disabled` necesitan una fuente que explique qué se pierde.
- Sin datos personales ni rutas absolutas del equipo de nadie.
