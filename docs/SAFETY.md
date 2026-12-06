# SAFETY — modelo de seguridad de PC_Upgrade

Principio: **la app observa por defecto y solo cambia algo cuando el usuario lo ha visto, entendido y confirmado.** Todo cambio se puede revertir o, si no se puede, se dice antes con claridad.

## 1. Modos de ejecución
| Modo | Qué hace | Cuándo |
|---|---|---|
| `read-only` | Solo lee y analiza. Ninguna acción disponible. | Por defecto al abrir la app. |
| `dry-run` | Calcula exactamente qué haría cada acción y lo muestra (diff de estado), sin tocar nada. | Siempre antes de aplicar; también en tests. |
| `apply` | Ejecuta acciones confirmadas. | Solo en compilaciones con la feature `apply` y tras confirmación explícita. |

## 2. Barrera en compilación (feature `apply`)
- Las funciones que escriben en el sistema (registro, servicios, tareas, archivos, inicio) viven detrás de `#[cfg(feature = "apply")]`.
- Desarrollo y tests en el PC del usuario: **sin** `apply`. El backend real queda en solo lectura y la UI muestra «Modo simulación».
- La release se compila con `--features apply`. La CI comprueba ambas variantes.
- Los tests de escritura usan el backend simulado (`sys-fake`) o carpetas temporales propias que se crean y borran en el test.

## 3. Ciclo de vida de una acción
1. **Proponer:** cada acción es un tipo concreto (p. ej. `SetServiceStartType { name, from, to }`) con nivel de riesgo (Bajo / Medio / Alto), explicación y reversibilidad (Total / Parcial / Ninguna).
2. **Vista previa:** se muestra qué cambia (antes → después), por qué y cómo se revierte.
3. **Confirmar:** confirmación explícita por lote. Las acciones de riesgo Alto o irreversibles exigen una confirmación adicional y no vienen marcadas por defecto.
4. **Instantánea:** antes de aplicar, se guarda el estado anterior en el diario. Antes de un lote que toca el sistema, se crea un punto de restauración (si está activado; si no, se avisa).
5. **Aplicar:** cada acción es atómica; un fallo detiene el lote y ofrece revertir lo ya aplicado.
6. **Registrar:** entrada en `%LOCALAPPDATA%\PC_Upgrade\journal\` (JSON Lines): fecha, acción, estado anterior, resultado.
7. **Revertir:** desde el historial de la app, por acción o por lote.

## 4. Borrado de archivos
- La app **nunca borra por su cuenta**. Propone candidatos (temporales, cachés…) con tamaño y motivo.
- Por defecto se envía a la Papelera. El borrado permanente es una opción explícita con aviso de que no se puede deshacer.
- Lista de rutas protegidas que nunca se proponen (sistema, perfil del usuario fuera de cachés conocidas, carpetas de otros usuarios, etc.).
- Solo se borra **contenido**: nunca se borra ni se recrea la carpeta raíz, y nunca se cambian propietarios ni permisos (ACL). Origen: `LEGACY_REVIEW.md` §7.

## 5. Elevación (ver ADR-005)
- La app nunca arranca elevada. El broker elevado solo ejecuta acciones tipadas de una lista cerrada, valida cada parámetro y solo habla con su proceso padre por una pipe con ACL del usuario actual.
- La UI muestra claramente cuándo hay una sesión elevada activa.

## 6. Cosas que la app no hará
- «Limpiar» la RAM forzando el vaciado de working sets de forma periódica (empeora el rendimiento).
- Desactivar Windows Update, Defender o protecciones de seguridad como parte de un perfil (como mucho, se informa y el usuario decide manualmente con advertencia).
- Ejecutar scripts o comandos arbitrarios descargados o proporcionados por terceros.
- Conectarse a internet.

## 7. Reglas durante el desarrollo (PC del usuario)
- Ningún cambio real en el sistema sin permiso explícito del usuario **para esa prueba concreta**, con explicación previa de qué ocurre, el riesgo y cómo revertirlo.
- Los scripts de `legacy_scripts/` solo se leen como texto; nunca se ejecutan.
