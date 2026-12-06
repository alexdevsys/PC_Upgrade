# LEGACY_REVIEW — revisión de `legacy_scripts/`

> Análisis **estático**: ningún script se ha ejecutado (CLAUDE.md, ADR-008). La carpeta no se publica; aquí solo se resume qué hace cada elemento, su riesgo y qué se aprovecha. Revisado el 2026-12-06.
>
> Veredictos: **aprovechar** (la idea entra tal cual) · **adaptar** (la idea es válida pero se rehace con otro diseño) · **descartar** (perjudicial o contrario a SAFETY) · **obsoleto** (ya no aplica a Windows 10/11).

## Resumen

| Elemento | Qué es | Riesgo | Veredicto |
|---|---|---|---|
| `optimizar_PC.bat` | Borra temporales, Prefetch, caché de FiveM y vacía la Papelera | Medio | **Adaptar** (limpieza propuesta, no automática) |
| `Optimizar Ram/Eliminar archivos temporales.bat` | Igual que el anterior + `takeown` sobre carpetas de Windows | **Alto** | **Descartar** (salvo la idea de limpiar temporales, ya cubierta) |
| `Optimizar Ram/ReduceMemory/` | Binario de terceros (Sordum) que vacía working sets | Medio | **Descartar** (SAFETY §6) |
| `Optimizar Ram/RAMMap/` | Sysinternals RAMMap (diagnóstico y vaciado de listas de memoria) | Bajo/Medio | **Adaptar** la parte de diagnóstico; descartar el vaciado |
| `Optimizar Ram/Servicios Windows/comando.txt` | `iwr -useb https://christitus.com/win \| iex` | **Alto** | **Descartar** el método; revisar los ajustes uno a uno (abajo) |
| `Optimizar Ram/Servicios Windows/1.png`, `2.png` | Capturas del Administrador de tareas «antes/después» | — | Lección de medición (abajo) |
| `Optimizar Ram/Servicios Windows/3.png` | Captura de la pestaña *Tweaks* de WinUtil | — | Tabla de ajustes (abajo) |
| `Analisis_consumo_tokens_PresenceForge.md` | Nota personal sobre consumo de tokens de otro proyecto | — | Ya incorporada en `WORKFLOW.md`; no afecta al producto |

---

## 1. `optimizar_PC.bat`

**Qué hace:** pide pulsar Enter y ejecuta `rmdir /s /q` sobre: caché de FiveM (`server-cache`, `server-cache-priv`), `C:\Windows\Temp`, `%TEMP%`/`%TMP%` (varias veces, con alias repetidos), `C:\Windows\Prefetch` y la ruta heredada de XP `%USERPROFILE%\Local Settings\Temp`. Intenta sumar el espacio liberado y al final ejecuta `Clear-RecycleBin -Confirm:$false`.

**Problemas encontrados (sin ejecutarlo):**
1. **El contador de espacio no funciona:** busca la línea con `findstr /c:"Bytes"` (mayúscula), pero `dir` escribe «bytes» en minúscula tanto en español como en inglés → nunca encuentra la línea y el total sale 0. Además `set /a` es de 32 bits (desborda por encima de ~2 GB), `afterSize` arrastra valores de la carpeta anterior y la conversión a GB (`:~0,-9`) trunca texto, no divide.
2. **Borra Prefetch:** Windows lo regenera y lo usa para acelerar el arranque de programas; borrarlo hace que los siguientes arranques sean **más lentos**. No aporta espacio relevante.
3. **Borra la carpeta raíz de `%TEMP%`**, no solo su contenido: los programas abiertos que tengan archivos ahí fallan o dejan la carpeta a medias (los errores se ocultan con `2>nul`).
4. `C:\Windows\Temp` requiere administrador; sin elevar falla en silencio.
5. **Vacía la Papelera sin confirmación ni aviso del tamaño**: irreversible.
6. No comprueba si FiveM está abierto antes de borrar su caché.

**Qué se aprovecha:**
- La **lista de ubicaciones** es razonable como punto de partida para la base de conocimiento (`KNOWLEDGE_BASE.md`): temporales de usuario, temporales de Windows y cachés de juegos/apps (FiveM como ejemplo).
- En la app: se **proponen** con tamaño real calculado bien (64 bits), solo el **contenido** (nunca la carpeta raíz), saltando archivos en uso o modificados en las últimas 24 h, comprobando que la app dueña de la caché no está abierta, y enviando a la Papelera por defecto (SAFETY §4).
- Vaciar la Papelera: acción explícita, mostrando antes su tamaño (`SHQueryRecycleBinW`) y avisando de que es irreversible.

**Veredicto:** **adaptar** (limpieza de temporales y cachés), **descartar** Prefetch.

## 2. `Optimizar Ram/Eliminar archivos temporales.bat`

**Qué hace:** cuenta atrás de 3 s y lanza una secuencia de borrados de `C:\Windows\Temp`, `%TEMP%`, Prefetch y rutas de Windows 9x; ejecuta `takeown /f ... /r /d y` sobre `%TEMP%` y **`C:\Windows\Temp`**, borra y recrea esas carpetas y vacía la Papelera sin confirmar.

**Problemas encontrados:**
1. **`takeown` recursivo sobre `C:\Windows\Temp`** cambia el propietario de todo su contenido al usuario actual. No se revierte fácilmente y altera la seguridad de una carpeta que usan servicios del sistema. **Riesgo alto.**
2. **Borrar y recrear `C:\Windows\Temp` con `MKDIR`** le da los permisos heredados de `C:\Windows` en lugar de su ACL especial (que permite a los usuarios crear archivos pero no leer los de otros). Puede romper instaladores y servicios que escriben ahí.
3. Comandos rotos u obsoletos: `d /s /f /q` (errata de `del`), `deltree` (no existe desde Windows 2000), `c:\windows\tempor~1` y `c:\windows\tmp` (rutas de Windows 9x).
4. Prefetch y Papelera: los mismos problemas que en el script anterior.
5. Pese a estar en la carpeta «Optimizar Ram», **no hace nada con la RAM**: libera disco, no memoria.

**Veredicto:** **descartar** (todo lo útil ya está cubierto por el punto 1). Regla derivada para la app: **nunca** cambiar propietarios ni ACL, y **nunca** borrar/recrear carpetas del sistema; solo su contenido.

## 3. `ReduceMemory` (Sordum, v1.6)

**Qué es:** binario cerrado de terceros (no redistribuible) que, según su propio archivo de idiomas, «vacía el working set» de los procesos, con temporizador y umbral automáticos (configuración guardada: cada 120 s si la RAM supera el 100 %, arranque con Windows, oculto en la bandeja).

**Análisis:** vaciar working sets (`EmptyWorkingSet`) mueve páginas a la lista standby/modificada; el «RAM libre» del Administrador de tareas sube, pero los procesos vuelven a necesitar esas páginas y provocan fallos de página (y, si se habían escrito al archivo de paginación, lecturas de disco). El resultado habitual son **tirones y más uso de disco**, no más rendimiento. Windows ya recorta working sets por sí mismo cuando hay presión de memoria.

**Veredicto:** **descartar** (ya prohibido en SAFETY §6). La app explicará por qué la «RAM libre» baja no es un problema y qué hacer si de verdad falta memoria (identificar el proceso que consume, cerrar o desinstalar, ampliar RAM).

## 4. `RAMMap` (Sysinternals)

**Qué es:** herramienta de Microsoft/Sysinternals para ver cómo se usa la memoria física (activa, standby, modificada, por tipo y por archivo) y, opcionalmente, vaciar listas (*Empty Standby List*, *Empty Working Sets*). Licencia: uso permitido, **redistribución no** (por eso queda fuera del repo, ADR-008).

**Veredicto:**
- **Adaptar** el diagnóstico: mostrar en la vista de memoria el desglose en uso / modificada / standby / libre / commit con contadores PDH accesibles sin administrador (ver `WINDOWS_APIS.md`). Ayuda a explicar por qué «la RAM está llena» es normal.
- **Descartar** el vaciado de listas como acción o perfil, por el mismo motivo que ReduceMemory. Como mucho, se menciona en la ayuda como herramienta externa de diagnóstico.

## 5. `comando.txt` → WinUtil (Chris Titus Tech)

**Qué hace:** `iwr -useb https://christitus.com/win | iex` descarga un script de internet y lo **ejecuta al momento con los permisos de la sesión**, sin ver su contenido ni fijar versión. Si el dominio o el servidor se comprometen, se ejecuta lo que haya en ese momento.

**Veredicto del método:** **descartar** (SAFETY §6: nada de ejecutar código descargado; ADR-006: la app no usa red).

**Ajustes de la captura `3.png`, uno a uno.** Ningún código de WinUtil se copia; solo se evalúan las ideas.

| Ajuste | Veredicto | Motivo / cómo entra en la app |
|---|---|---|
| Run OO ShutUp | Descartar | Ejecuta otro programa de terceros. |
| Disable Telemetry | Adaptar | Solo el nivel de diagnóstico que permite la edición (Home/Pro no bajan de «Requerido») y el servicio `DiagTrack` en perfiles no conservadores, con explicación. Sin tocar el archivo `hosts` ni el firewall. |
| Disable Wifi-Sense | Obsoleto | Eliminado de Windows 10 en 2018 (1803). |
| Disable Activity History | Adaptar | Ajuste de privacidad reversible (directiva del equipo: requiere administrador). Bajo impacto en rendimiento: se presenta como privacidad. |
| Delete Temporary Files | Adaptar | Ver punto 1. |
| Run Disk Cleanup | Adaptar | Mismas categorías detectadas por la app (fase 4); limpieza de componentes de Windows Update como acción explícita, no automática. |
| Disable Location Tracking | Adaptar | Privacidad, reversible; no es rendimiento. |
| Disable Homegroup | Obsoleto | Grupo Hogar eliminado en 1803. |
| Disable Storage Sense | Descartar | Es la limpieza automática de Windows; desactivarla empeora el problema que queremos resolver. Si acaso, recomendar **activarlo**. |
| Disable Hibernation | Adaptar | Libera `hiberfil.sys` (varios GB) pero desactiva el inicio rápido y la hibernación; mala idea en portátiles. Propuesta con aviso, por perfil, reversible. |
| Disable GameDVR | Adaptar | La grabación en segundo plano de Game Bar sí cuesta rendimiento en juegos; reversible (registro de usuario). Perfil Gaming. |
| Set Services to Manual | Adaptar | No «todos a manual»: solo servicios conocidos de la base de conocimiento, con dependencias comprobadas y recomendación por perfil. |
| Ultimate Performance plan | Adaptar | Informar del plan activo; en sobremesa ofrecer Alto/Máximo rendimiento; en portátil, no. Reversible (se guarda el plan anterior). |
| Disable UAC | Descartar | Debilita la seguridad (SAFETY §6). |
| Remove ALL MS Store Apps | Descartar | Rompe funciones del sistema, difícil de revertir. |
| Remove Microsoft Edge | Descartar | Componente del sistema; WebView2 y otras apps dependen de él. |
| Remove OneDrive | Adaptar (solo informar) | Mostrar su impacto en inicio/procesos y desactivar su arranque (reversible). Desinstalar: el usuario lo hace desde Configuración. |
| Disable Notification Tray/Calendar | Descartar | Cosmético y molesto, sin ganancia medible. |
| Set Display for Performance | Adaptar | Efectos visuales: ganancia pequeña, útil en equipos modestos; reversible. |
| Show File Extensions, Classic Right-Click, NumLock, Mouse Acceleration, Verbose logon, Time UTC | Fuera de alcance | Preferencias, no rendimiento. |
| Disable/Enable IPv6, DNS | Descartar | Red: fuera de alcance y riesgo de romper la conectividad. |
| Bing Search in Start Menu / Dark Theme | Fuera de alcance | Preferencias. |

## 6. Capturas `1.png` y `2.png` (antes / después)

Muestran el Administrador de tareas con unos 150 procesos y 3,6 GB de RAM en uso frente a unos 111 procesos y 3,2 GB después de aplicar ajustes. **Pero la segunda captura se tomó a los 5 minutos de arrancar el equipo y la primera tras 6 horas encendido**: buena parte de la diferencia es el reinicio, no los ajustes.

**Lección para la app:** las comparaciones antes/después se hacen en condiciones equivalentes (mismo tiempo desde el arranque, mismas apps abiertas) y se informa del margen de error. En la fase 7, cada optimización indica qué mide y cómo, y no se prometen mejoras que no se hayan medido.

## 7. Reglas que salen de esta revisión

1. Limpiar **contenido**, nunca borrar/recrear carpetas del sistema ni cambiar propietarios o ACL.
2. Prefetch, Storage Sense y «vaciar la RAM» quedan fuera.
3. Nada de ejecutar scripts descargados ni programas de terceros.
4. Todo borrado muestra el tamaño real antes y va a la Papelera por defecto.
5. Las mejoras se miden con método; las capturas sueltas no cuentan.
