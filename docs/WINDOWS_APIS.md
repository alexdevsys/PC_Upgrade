# WINDOWS_APIS — mapa de APIs por función

> Qué API usa cada función, si necesita administrador y su coste. Todo en el crate `windows` (ADR-014). Se consulta por secciones.
> Marcas: **[admin]** requiere elevación · **[apply]** solo existe con la feature `apply` · **[verificar]** dato a confirmar con código en su fase antes de depender de él.

Índice: 1. Sistema · 2. Procesos · 3. Memoria · 4. CPU · 5. Disco (actividad) · 6. GPU · 7. Red · 8. Servicios · 9. Tareas programadas · 10. Inicio · 11. Volúmenes y tipo de disco · 12. Escaneo de disco · 13. Borrado y Papelera · 14. Puntos de restauración · 15. Elevación y broker · 16. Energía · 17. Otros ajustes · 18. Detectores

## 1. Sistema
| Dato | API | Notas |
|---|---|---|
| Versión real y build | `RtlGetVersion` (ntdll) + `UBR` en `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion` | `GetVersionEx` miente sin manifiesto. Win10 vs Win11: build ≥ 22000. |
| Edición (Home/Pro…) | `EditionID` en la misma clave | Para saber qué directivas respeta Windows. |
| Portátil o sobremesa | `GetSystemPowerStatus` (batería) + `GetPwrCapabilities` (`SystemBatteriesPresent`) | Afecta a recomendaciones de energía/hibernación. |
| Idioma de la UI | `GetUserDefaultUILanguage` | i18n inicial. |
| Rutas conocidas | `SHGetKnownFolderPath` (`FOLDERID_LocalAppData`, `FOLDERID_Startup`, `FOLDERID_CommonStartup`…) | Nunca construir rutas con variables de entorno a mano. |

## 2. Procesos
| Dato | API | Coste / permisos |
|---|---|---|
| Lista + CPU + memoria + IO de **todos** los procesos | `NtQuerySystemInformation(SystemProcessInformation)` | **Una llamada por muestra.** Incluye tiempos de CPU, working set, private bytes (`PagefileUsage`), commit, contadores de IO, hilos, handles y PID padre. Sin admin. Buffer reutilizado entre muestras (se agranda si devuelve `STATUS_INFO_LENGTH_MISMATCH`). |
| Ruta del ejecutable | `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` | Sin admin para casi todo; los protegidos devuelven acceso denegado → se muestra el nombre corto. **Cacheado por (PID, hora de creación)**: solo se pide para procesos nuevos. |
| Descripción y editor | `GetFileVersionInfoSizeExW` + `GetFileVersionInfoExW` + `VerQueryValueW` (`CompanyName`, `FileDescription`) | Cacheado por ruta. |
| Firmante digital | `WinVerifyTrust` + `WTHelperProvDataFromStateData` | Caro: solo bajo demanda (detalle de un proceso, informe) y cacheado por ruta. |
| Servicios dentro de cada `svchost` | `EnumServicesStatusExW` (`SERVICE_STATUS_PROCESS.dwProcessId`) | Para agrupar por servicio en lugar de «Host de servicio». |
| Agrupar por aplicación | PID padre + ruta + editor | Árbol en memoria; sin llamadas extra. |

Descartado: `CreateToolhelp32Snapshot` + `GetProcessMemoryInfo` por proceso (N+1 llamadas por muestra).

## 3. Memoria
| Dato | API | Notas |
|---|---|---|
| Total, disponible, carga | `GlobalMemoryStatusEx` | Barato. |
| Commit, caché del sistema, kernel | `GetPerformanceInfo` | Barato. |
| Listas standby / modificada / libre (estilo RAMMap) | PDH: `\Memory\Standby Cache Normal Priority Bytes`, `…Reserve Bytes`, `…Core Bytes`, `\Memory\Modified Page List Bytes`, `\Memory\Free & Zero Page List Bytes` | Sin admin. Usar los nombres **no localizados** con `PdhAddEnglishCounterW` (los nombres cambian con el idioma del sistema). `SystemMemoryListInformation` exige un privilegio de administrador [verificar] → no se usa. |
| Fallos de página | PDH `\Memory\Page Faults/sec`, `\Memory\Pages Input/sec` | Para detectar «poca RAM de verdad» (paginación a disco), no solo «RAM alta». |

## 4. CPU
| Dato | API | Notas |
|---|---|---|
| Uso total | `GetSystemTimes` (deltas) | Barato. |
| Por proceso | deltas de `KernelTime + UserTime` de la sección 2 / tiempo transcurrido / núcleos | Sin llamadas extra. |
| Frecuencia / núcleos | `GetLogicalProcessorInformationEx`, `CallNtPowerInformation(ProcessorInformation)` | Una vez al arrancar. |

## 5. Disco (actividad)
| Dato | API | Notas |
|---|---|---|
| IO por proceso | contadores de IO de la sección 2 | Incluye todo IO (disco, red, dispositivos): se etiqueta como «IO», no «disco». |
| Tiempo activo por disco («disco al 100 %») | PDH `\PhysicalDisk(*)\% Idle Time` (activo = 100 − idle), `Avg. Disk Queue Length`, `Disk Bytes/sec` | Sin admin. Mismo criterio que el Administrador de tareas. |

## 6. GPU (solo con la vista abierta)
| Dato | API | Notas |
|---|---|---|
| Uso por proceso y motor | PDH `\GPU Engine(*)\Utilization Percentage` (instancias `pid_<N>_…_engtype_3D`, etc.) | Sin admin. La expansión del comodín es cara: se hace al abrir la vista y se refresca la lista de instancias cada pocos segundos. |
| Memoria GPU por proceso | PDH `\GPU Process Memory(*)\Dedicated Usage` / `Shared Usage` | Sin admin. |
| Adaptadores y presupuesto de VRAM | DXGI: `CreateDXGIFactory1`, `IDXGIAdapter3::QueryVideoMemoryInfo` | Una vez. |

## 7. Red
| Dato | API | Notas |
|---|---|---|
| Tráfico total por interfaz | `GetIfTable2` (deltas) | Sin admin. |
| Conexiones por proceso | `GetExtendedTcpTable` / `GetExtendedUdpTable` (`*_OWNER_PID`) | Sin admin; sin bytes. |
| Bytes por proceso | ETW, proveedor `Microsoft-Windows-Kernel-Network`, sesión en tiempo real | **[admin]**. Solo si hay sesión elevada y la vista está abierta. Se implementa en el broker o se deja para después de la v0.1 si el coste es alto. |

## 8. Servicios
| Operación | API | Permisos |
|---|---|---|
| Listar | `OpenSCManagerW(SC_MANAGER_ENUMERATE_SERVICE)` + `EnumServicesStatusExW(SERVICE_WIN32)` | Sin admin. |
| Configuración | `OpenServiceW(SERVICE_QUERY_CONFIG)` + `QueryServiceConfigW` (tipo de inicio, binario, cuenta, dependencias) | Sin admin para casi todos; los que nieguen acceso se marcan. |
| Inicio retrasado, descripción, disparadores | `QueryServiceConfig2W` (`SERVICE_CONFIG_DELAYED_AUTO_START_INFO`, `…_DESCRIPTION`, `…_TRIGGER_INFO`) | La descripción puede ser una referencia `@dll,-id` → `SHLoadIndirectString`. |
| Dependientes | `EnumDependentServicesW` | Para avisar antes de desactivar. |
| Servicios por usuario (`*_xxxxx`) | Se detectan por `SERVICE_USER_SERVICE` / sufijo; se agrupan con su plantilla | Su tipo de inicio vive en la plantilla. |
| Cambiar tipo de inicio | `ChangeServiceConfigW` (+ `ChangeServiceConfig2W` para retrasado) | **[admin] [apply]**. Si Windows lo deniega incluso a un administrador (servicios protegidos), **no** se fuerza por registro: se informa. |
| Parar | `ControlService(SERVICE_CONTROL_STOP)` | **[admin] [apply]**. Solo como parte de una acción confirmada. |

## 9. Tareas programadas
| Operación | API | Permisos |
|---|---|---|
| Conectar | COM: `CoCreateInstance(CLSID_TaskScheduler)` → `ITaskService::Connect` | Hilo de trabajo con `CoInitializeEx(COINIT_MULTITHREADED)`. |
| Recorrer | `ITaskFolder::GetFolders` (recursivo) + `GetTasks(TASK_ENUM_HIDDEN)` | Algunas carpetas de sistema niegan lectura sin admin → «requiere administrador». |
| Detalle | `IRegisteredTask`: `Path`, `Enabled`, `State`, `LastRunTime`, `NextRunTime`, `Definition` → acciones (`IExecAction::Path/Arguments`), disparadores (inicio de sesión, arranque, inactividad…), `Principal` (`UserId`, `RunLevel`), `RegistrationInfo::Author` | Las tareas con disparador de inicio de sesión aparecen también en la vista de Inicio. |
| Activar/desactivar | `IRegisteredTask::put_Enabled` | **[apply]**; **[admin]** para tareas del sistema o de otros usuarios. Nunca se borran tareas. |

## 10. Inicio
| Origen | Dónde | Notas |
|---|---|---|
| Registro | `HKCU` y `HKLM\Software\Microsoft\Windows\CurrentVersion\Run` y `RunOnce`; `HKLM\Software\WOW6432Node\…\Run` | `RegOpenKeyExW(KEY_READ \| KEY_WOW64_64KEY)` + `RegEnumValueW`. |
| Carpetas | `FOLDERID_Startup`, `FOLDERID_CommonStartup` | Resolver accesos directos `.lnk` con `IShellLinkW` para mostrar el destino. |
| Estado activado/desactivado | `…\Explorer\StartupApproved\Run`, `Run32`, `StartupFolder` (HKCU y HKLM) | Valor binario de 12 bytes: primer byte par = activado, impar = desactivado (`0x02`/`0x03` habituales), seguido de un FILETIME (comprobado en la fase 5, ADR-020). **Desactivar = escribir aquí**, como el Administrador de tareas: reversible, sin borrar la entrada original. **[apply]**, **[admin]** solo para las de HKLM. |
| Apps de la Store | `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\<paquete>\<tarea>` valor `State` | Solo lectura en v0.1 [verificar]. |
| Solo mostrar (nunca editar) | `Winlogon\Shell`, `Winlogon\Userinit`, `Policies\Explorer\Run`, servicios automáticos, tareas de inicio de sesión | Se listan para dar el cuadro completo; cambiarlos queda fuera. |

## 11. Volúmenes y tipo de disco
| Dato | API | Notas |
|---|---|---|
| Unidades | `GetLogicalDriveStringsW`, `GetDriveTypeW`, `GetVolumeInformationW`, `GetDiskFreeSpaceExW` | Sin admin. |
| Volumen → disco físico | `CreateFileW("\\\\.\\C:", 0, …)` + `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` | Acceso 0: sin admin. |
| HDD vs SSD | `IOCTL_STORAGE_QUERY_PROPERTY` con `StorageDeviceSeekPenaltyProperty` (`IncursSeekPenalty`) | Sin admin. |
| SATA vs NVMe | `IOCTL_STORAGE_QUERY_PROPERTY` con `StorageDeviceProperty` (`BusType == BusTypeNvme / BusTypeSata`) | Sin admin. Alternativa WMI `MSFT_PhysicalDisk.MediaType` descartada por lenta. |

## 12. Escaneo de disco (fase 4)
| Opción | API | Comentario |
|---|---|---|
| A (en PLAN) | `FindFirstFileExW(FindExInfoBasic, FIND_FIRST_EX_LARGE_FETCH)` | Rápida; da tamaño lógico, no el tamaño en disco. |
| B (candidata) | `CreateFileW(dir, FILE_LIST_DIRECTORY, …, FILE_FLAG_BACKUP_SEMANTICS)` + `GetFileInformationByHandleEx(FileIdExtdDirectoryInfo / FileFullDirectoryInfo)` | Devuelve en lote `EndOfFile` **y** `AllocationSize` (tamaño en disco) sin una llamada por archivo. **Medir A vs B en la fase 4.** |
| Comunes | Saltar `FILE_ATTRIBUTE_REPARSE_POINT` (junctions, symlinks, OneDrive a la carta), prefijo `\\?\` para rutas largas, contar archivos con hard links una sola vez (por File ID) | |
| MFT (opcional) | `FSCTL_ENUM_USN_DATA` en el volumen | **[admin]**, solo NTFS. |

## 13. Borrado y Papelera
| Operación | API | Notas |
|---|---|---|
| Enviar a la Papelera | COM `IFileOperation` con `FOFX_RECYCLEONDELETE` + `FOF_NOCONFIRMATION` (ya confirmamos nosotros) | **[apply]**. Por lotes; informa de archivos en uso y los salta. |
| Borrado permanente | `IFileOperation` sin `FOFX_RECYCLEONDELETE` | **[apply]**, opción explícita (SAFETY §4). |
| Tamaño de la Papelera | `SHQueryRecycleBinW` | Sin admin. |
| Vaciar Papelera | `SHEmptyRecycleBinW` | **[apply]**, irreversible: confirmación adicional. |
| Limpieza de componentes de Windows | DISM API (`DismInitialize`…) o `cleanmgr` no interactivo [verificar] | **[admin] [apply]**. Aplazada (fase 7): no está en el motor de limpieza. |
| Borrar en carpetas del sistema (broker) | `CreateFileW` con `FILE_FLAG_OPEN_REPARSE_POINT` + `GetFinalPathNameByHandleW` + `SetFileInformationByHandle(FileDispositionInfo)` | **[admin] [apply]**. Por handle, comprobando la ruta final (ADR-022). |

## 14. Puntos de restauración
| Operación | API | Notas |
|---|---|---|
| Crear | `SRSetRestorePointW` (srclient.dll) con `BEGIN_SYSTEM_CHANGE`/`END_SYSTEM_CHANGE` | **[admin] [apply]**, en el broker. Windows **omite** la creación si ya hay uno de las últimas 24 h (`SystemRestorePointCreationFrequency`): se detecta y se informa del punto existente en lugar de fallar en silencio. |
| ¿Protección activada? / listar | WMI `root\default:SystemRestore` y `SystemRestoreConfig` [verificar] | Si está desactivada se avisa antes del lote (SAFETY §3.4). |

## 15. Elevación y broker
| Operación | API |
|---|---|
| ¿Elevado? | `OpenProcessToken` + `GetTokenInformation(TokenElevation, TokenElevationType)` |
| Lanzar broker | `ShellExecuteExW` con `lpVerb = "runas"`, `SEE_MASK_NOCLOSEPROCESS` → `GetProcessId(hProcess)` **[apply]** |
| Pipe | `CreateNamedPipeW` (`PIPE_ACCESS_DUPLEX \| FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`), DACL con `ConvertStringSecurityDescriptorToSecurityDescriptorW` para el SID del usuario |
| Verificar extremos | `GetNamedPipeClientProcessId`, `GetNamedPipeServerProcessId`, `QueryFullProcessImageNameW` |
| Vigilar al padre | `OpenProcess(SYNCHRONIZE)` + `WaitForSingleObject` |

## 16. Energía
| Operación | API |
|---|---|
| Plan activo / lista / nombre | `PowerGetActiveScheme`, `PowerEnumerate`, `PowerReadFriendlyName` |
| Cambiar plan | `PowerSetActiveScheme` **[apply]** (se guarda el anterior) |
| Máximo rendimiento | `PowerDuplicateScheme` del GUID `e9a42b02-d5df-448d-aa00-03f14749eb61` **[admin] [apply]** |
| Hibernación | `GetPwrCapabilities` (`SystemS4`, `HiberFilePresent`); desactivar: `CallNtPowerInformation(SystemReserveHiberFile)` **[admin] [apply]** [verificar] |

## 17. Otros ajustes (registro, lista cerrada `KnownKey`)
| Ajuste | Clave | Permisos |
|---|---|---|
| Grabación en segundo plano de Game Bar | `HKCU\System\GameConfigStore\GameDVR_Enabled`, `HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR\AppCaptureEnabled` | Usuario |
| Efectos visuales | `HKCU\…\Explorer\VisualEffects\VisualFXSetting` + `SystemParametersInfoW` para aplicar en caliente | Usuario |
| Historial de actividad | `HKLM\SOFTWARE\Policies\Microsoft\Windows\System\PublishUserActivities` | [admin] |
| Nivel de diagnóstico | `HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection\AllowTelemetry` (Home/Pro: mínimo efectivo 1) | [admin] |

Todas las escrituras: `RegSetValueExW` / `RegDeleteValueW` **[apply]**, guardando antes el valor previo (o su ausencia) en el diario.

## 18. Detectores (fase 3)
| Detector | Fuente |
|---|---|
| Varios antivirus activos | WMI `root\SecurityCenter2:AntiVirusProduct` (`displayName`, `productState`), solo en ediciones cliente + procesos conocidos de la base de conocimiento |
| Overlays (Discord, Steam, NVIDIA, Game Bar, RTSS…) | Procesos conocidos de la base de conocimiento |
| Navegador con demasiados procesos | Agrupación por aplicación (sección 2); extensiones leyendo los archivos del perfil (`Preferences`, `extensions.json`) en solo lectura |
| Servicios pesados | Servicios por `svchost` (sección 2) × CPU/RAM |
| Poca RAM de verdad | Disponible baja **y** paginación alta (sección 3) |
| Disco al 100 % | Tiempo activo (sección 5) sostenido, y qué procesos hacen IO |
