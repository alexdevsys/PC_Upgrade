# DECISIONS — PC_Upgrade

> Registro de decisiones (ADR-lite). Solo se añaden entradas; si una decisión cambia, se crea otra que la sustituye y se marca la antigua como «Sustituida por ADR-N».
> Formato: contexto · decisión · alternativas · consecuencias.

---

## ADR-001 — Lenguaje: Rust · Aceptada (2026-12-06)
- **Contexto:** se pide máximo rendimiento, bajo consumo, `.exe` portable y acceso profundo a Windows.
- **Decisión:** Rust estable (1.100 instalado), crate oficial `windows` (windows-rs) para las APIs de Win32/COM/WMI.
- **Alternativas:** C#/.NET (nativo de Windows, pero más pesado y sin SDK instalado); Python/PowerShell (lentos para escanear discos y difíciles de empaquetar ligeros).
- **Consecuencias:** binario único, sin runtime. Más esfuerzo de desarrollo en las partes COM (Task Scheduler) y ETW.

## ADR-002 — Interfaz: escritorio con egui/eframe · Aceptada, renderer por confirmar en fase 1-2 (2026-12-06)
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

## ADR-005 — Elevación: broker elevado bajo demanda, una vez por ejecución · Aceptada (2026-12-06)
- **Contexto:** el usuario quiere que los permisos de administrador se pidan solo para acciones concretas y, aceptados una vez, no se vuelvan a pedir hasta cerrar el programa.
- **Decisión:** la app se ejecuta siempre sin elevar (`asInvoker`). La primera vez que una acción confirmada necesita permisos, se lanza el mismo exe en modo broker con `ShellExecuteExW("runas")` → UAC. El broker vive hasta que se cierra la app y se comunica por una *named pipe* con ACL restringida al usuario actual y nombre aleatorio. Verifica que el cliente es su proceso padre, solo acepta **acciones tipadas de una lista cerrada** (nunca comandos o rutas arbitrarias) y termina si el padre muere.
- **Alternativas:** reiniciar toda la app elevada (pierde estado y deja toda la GUI con privilegios: más superficie de ataque); pedir UAC en cada acción (molesto, contrario a lo pedido).
- **Consecuencias:** un solo aviso de UAC por ejecución. El broker es la pieza más sensible: tendrá revisión de seguridad propia en la fase 8.

## ADR-006 — Privacidad: sin telemetría ni red · Aceptada (2026-12-06)
- **Decisión:** la app no hace ninguna conexión de red (sin telemetría, sin comprobación de actualizaciones automática). Datos locales en `%LOCALAPPDATA%\PC_Upgrade\` (ajustes, diario, informes). Los informes exportados los guarda el usuario donde quiera.
- **Consecuencias:** las actualizaciones son manuales desde GitHub Releases. La base de conocimiento va embebida en el exe.

## ADR-007 — Idiomas · Aceptada (2026-12-06)
- **Decisión:** UI en español e inglés (según el idioma del sistema, cambiable en ajustes). Código y comentarios en inglés. Documentos internos (`docs/`) en español. README en inglés con versión en español.
- **Pendiente (fase 1):** elegir mecanismo de i18n (crate ligero o tablas propias embebidas).

## ADR-008 — `legacy_scripts/` fuera del repositorio · Aceptada (2026-12-06)
- **Contexto:** contiene scripts y notas personales del usuario y binarios de terceros (RAMMap de Sysinternals, ReduceMemory), cuya licencia no permite redistribuirlos.
- **Decisión:** la carpeta está en `.gitignore`. Su evaluación se publica en `docs/LEGACY_REVIEW.md` sin copiar contenido personal. Nunca se ejecutan sus scripts.

## ADR-009 — Identidad pública y forma de trabajar · Aceptada (2026-12-06)
- **Decisión:** repo `alexdevsys/PC_Upgrade`, rama `main`, commits como `alexdevsys <alexdevsys@users.noreply.github.com>` (no expone el email personal). Fijado antes del primer push para no tener que reescribir el historial.
- Una sesión por fase, partiendo de PLAN/DECISIONS; verificación agrupada antes de cada push (ver `WORKFLOW.md`).
