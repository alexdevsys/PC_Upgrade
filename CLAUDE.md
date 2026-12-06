# PC_Upgrade — instrucciones para Claude

App de escritorio para Windows 10/11 (Rust, `.exe` portable, GPL-3.0, sin telemetría) que diagnostica y optimiza el PC de forma transparente y reversible.

## Al empezar cada sesión
1. Lee **solo** `docs/PLAN.md` y `docs/DECISIONS.md`. Lee otros documentos o código solo por la sección que necesites.
2. Trabaja **una fase (o un bloque) por sesión**. Al terminar: actualiza PLAN/DECISIONS, ejecuta la verificación y **para** para que el usuario revise.
3. Protocolo completo y aprendizajes de consumo: `docs/WORKFLOW.md` (léelo si vas a usar subagentes, CI o hacer una release).

## Reglas de seguridad (inquebrantables)
- **Nunca modifiques el sistema del usuario** (registro, servicios, tareas, inicio, archivos fuera del repo o de carpetas temporales propias) sin su permiso explícito en el chat **para esa prueba concreta**. Explica antes qué pasará, el riesgo y cómo revertirlo.
- Desarrollo y tests: solo lectura, `dry-run`, backend simulado o carpetas temporales creadas ad hoc.
- Las compilaciones de desarrollo van **sin** la feature `apply` (ver `docs/SAFETY.md`).
- Nunca ejecutes los scripts de `legacy_scripts/`: solo se analizan como texto. Esa carpeta no se sube al repo.
- Modelo de seguridad del producto: `docs/SAFETY.md`.

## Estilo
- Código, identificadores y comentarios en inglés. Documentos del proyecto (`docs/`) en español. UI en español e inglés.
- Rendimiento primero: sin dependencias pesadas, nada de polling innecesario, la UI nunca se bloquea.
- Edita con la herramienta Edit o scripts guardados en archivo; evita heredocs con escapes.
- Ejecuta `scripts/verify.ps1` (desde la fase 2) **antes de cada commit/push**, una vez y agrupado.
- Commits con identidad `alexdevsys <alexdevsys@users.noreply.github.com>` (ya configurada en el repo).
