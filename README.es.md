# PC Upgrade

[English](README.md) · **Español**

Una app de escritorio ligera y transparente para Windows 10/11 que ayuda a cualquiera a entender y mejorar su PC: ver qué consume de verdad CPU, RAM, disco, GPU y red; descubrir qué llena tus discos; revisar programas de inicio, tareas programadas y servicios; y aplicar optimizaciones seguras y reversibles.

> **Estado:** desarrollo inicial (fase de planificación). Todavía no hay nada que descargar.

## Principios
- **Solo lectura por defecto.** Nada cambia hasta que hayas visto una vista previa y lo confirmes.
- **Reversible.** Cada cambio queda registrado y se puede deshacer; antes de tocar el sistema se crea un punto de restauración.
- **Honesto.** Sin «limpiadores de RAM» ni alarmismo: cada recomendación explica su impacto y su riesgo.
- **Pide permisos de administrador solo cuando hacen falta**, una vez por ejecución.
- **Privado.** Sin telemetría y sin ninguna conexión a internet.
- **Rápido y pequeño.** Un único `.exe` portable escrito en Rust.

## Funciones previstas
- Monitor de recursos en tiempo real, agrupado por aplicación, con detección de cuellos de botella.
- Analizador de espacio (discos o carpetas) con *sugerencias* de limpieza y detección de HDD/SSD/NVMe.
- Programas de inicio, tareas programadas, servicios y procesos, explicados en lenguaje claro y con nivel de riesgo.
- Perfiles de optimización: Conservador, Equilibrado, Agresivo/Gaming.
- Interfaz en español e inglés.

## Licencia
[GPL-3.0](LICENSE)
