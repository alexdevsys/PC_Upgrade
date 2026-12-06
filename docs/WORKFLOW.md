# WORKFLOW — cómo trabajamos (y aprendizajes de consumo)

Basado en el análisis del proyecto anterior (PresenceForge): ~315 M tokens, 3 parones por el límite de 5 h. Causas principales: contexto enorme mantenido durante horas, 6 subagentes en Opus sin límites, reintentos por ediciones frágiles y CI rota. El objetivo aquí es la mitad de consumo para el mismo resultado.

> **gasto ≈ número de llamadas × tamaño medio del contexto** → bajar cualquiera de los dos.

## Protocolo de sesión
1. **Una sesión por fase o bloque.** Al empezar: «Lee CLAUDE.md, docs/PLAN.md y docs/DECISIONS.md y haz la fase N».
2. Al terminar: actualizar PLAN (estado + siguiente paso) y DECISIONS (si hubo decisiones), `scripts/verify.ps1`, commit y **parar**. El usuario abre una sesión nueva para la siguiente fase.
3. Si una sesión pasa de ~150 k de contexto, cerrar el bloque actual y proponer continuar en otra sesión.
4. Nunca «todas las fases seguidas».

## Lecturas
- No releer archivos ya leídos en la sesión; leer solo la sección necesaria (`offset`/`limit`, Grep).
- Documentos largos (ARCHITECTURE, SAFETY, LEGACY_REVIEW) se consultan por sección, no enteros.

## Subagentes
- Solo cuando aportan: máximo 2 a la vez, en **Sonnet** (Haiku para búsquedas triviales), preguntas cerradas y sin solaparse, **≤15 páginas web y ≤1 500 palabras** de respuesta con fuentes.
- Revisiones independientes (seguridad, UI): sí, pero acotadas y en Sonnet.

## Ediciones y comandos
- Editar con Edit/Write o con scripts guardados en archivo. Nada de `python - <<EOF` ni heredocs con escapes.
- Consola: forzar UTF-8 cuando un script lo necesite.
- Mediciones (RAM, tiempos, tamaños): **un solo script** que pruebe todas las combinaciones y saque una tabla.

## Verificación y CI
- `scripts/verify.ps1` **una vez, agrupado, antes de cada commit/push** (fmt, clippy, tests, ambas variantes de features).
- Si algo falla solo en la CI: reproducirlo en limpio en local (`CARGO_HOME`/`target` temporales) antes de hacer más commits de prueba.
- No esperar a la CI en bucle; comprobar una vez cuando haya terminado.

## Esfuerzo
- Alto: arquitectura, seguridad, broker elevado, depuración difícil.
- Medio/bajo: pasos mecánicos (commits, docs de estado, leer la CI, formato).

## Recomendado al usuario (fuera del repo)
- Desactivar en la app los conectores/plugins que este proyecto no usa (Artifacts, visualize, Docs, Chrome, computer-use, plugins de design…): cada herramienta cargada se paga en **cada** llamada.
- Revisar el consumo de vez en cuando (`/cost` o el indicador de uso).
