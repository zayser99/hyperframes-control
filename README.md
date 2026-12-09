# HyperFrames Control

Utilidad de escritorio ligera (macOS y Windows) para controlar manualmente la CLI
`hyperframes`: **comprobar el sistema**, **crear proyectos** (también desde un vídeo o un audio, o soltando una carpeta), arrancar y detener el **preview**, ejecutar **check** y **render**,
ver los logs en tiempo real, y detectar y matar procesos `hyperframes` **huérfanos**
lanzados fuera de la app (por ejemplo, por agentes de IA).

Construida con **Tauri 2** (Rust) + **React 19** + **Vite** + **TypeScript** + **Tailwind CSS 4**.

📖 **[Manual de uso con capturas](docs/manual/README.md)**

---

## Inicio rápido

```bash
pnpm add -g hyperframes   # CLI global (recomendado; si no, la app usa npx)
brew install ffmpeg       # solo si vas a renderizar (macOS)
pnpm install
pnpm tauri dev
```

En la app: **+** para añadir la carpeta de un proyecto HyperFrames → **Start Preview**.
Si algo no arranca, abre **Settings → Test CLI** para ver qué binario, versión y Node detecta.

---

## Requisitos

| Herramienta | Versión | Notas |
| --- | --- | --- |
| Node.js | 22.19 o superior | Lo exige la CLI de HyperFrames |
| pnpm | 10 o superior | **Único** gestor de paquetes del proyecto |
| Rust | estable (edición 2024) | `rustup` recomendado |
| macOS | 11 o superior | Para ejecutar la app |
| CLI `hyperframes` | 0.10.x | Global (`pnpm add -g hyperframes`) o vía `npx` (ver abajo) |
| FFmpeg + FFprobe | cualquiera reciente | Solo para **render** (`brew install ffmpeg` en macOS) |

> **CLI global o npx.** Si no hay un binario `hyperframes` en el PATH, la app usa
> `npx --yes hyperframes@latest` (opción activada por defecto en *Settings*). Funciona,
> pero cada arranque es más lento: se recomienda la instalación global.

## Desarrollo

```bash
pnpm install          # dependencias del frontend
pnpm tauri dev        # app en modo desarrollo con recarga en caliente
```

Otros comandos útiles:

```bash
pnpm build                                          # typecheck + build del frontend
cargo check --manifest-path src-tauri/Cargo.toml    # comprobar el backend
cargo test  --manifest-path src-tauri/Cargo.toml    # tests unitarios
```

### VS Code

La carpeta `.vscode/` trae todo listo:

- **F5 → "Tauri: Dev":** ejecuta `pnpm tauri dev`. No necesita extensiones.
- **F5 → "Tauri: Debug Rust":** breakpoints en el backend. Requiere la extensión
  **CodeLLDB** (VS Code la sugiere al abrir el proyecto). Arranca Vite solo y lo detiene
  al terminar.
- **⌘⇧B:** `pnpm tauri build`. El resto de tareas está en *Terminal → Run Task*:
  `tauri:build:universal`, `cargo:check`, `cargo:test`, `check:all`…

## Empaquetado

```bash
pnpm tauri build                                    # solo la arquitectura de tu máquina
pnpm tauri build --target universal-apple-darwin    # macOS universal (Intel + Apple Silicon)
```

El build universal necesita una vez `rustup target add x86_64-apple-darwin aarch64-apple-darwin`.

Salida:

- **macOS (nativo):** `src-tauri/target/release/bundle/` → `macos/HyperFrames Control.app` y
  `dmg/HyperFrames Control_<versión>_<arch>.dmg`
- **macOS (universal):** `src-tauri/target/universal-apple-darwin/release/bundle/dmg/HyperFrames Control_<versión>_universal.dmg`
- **Windows:** instaladores `.msi` / `.exe` (NSIS), compilando **en Windows**

Requiere macOS 11 o superior: la interfaz necesita el WebKit de Safari 16.4+.

### Firma en macOS

La app se firma **ad-hoc** (`"signingIdentity": "-"` en `tauri.conf.json`): una firma
válida pero anónima. No requiere cuenta de Apple ni certificado, y no contiene datos
personales. **No está notarizada**, así que macOS la bloquea la primera vez que se abre.

**Instalarla en otra Mac:**

1. Abre el `.dmg` y arrastra **HyperFrames Control** a *Aplicaciones*.
2. Ábrela. macOS avisa de que no puede verificarla; pulsa **OK**.
3. Ve a **Ajustes del Sistema → Privacidad y seguridad**, baja hasta el aviso sobre
   HyperFrames Control y pulsa **Abrir igualmente**. Confirma con tu contraseña.
4. Desde entonces se abre normalmente.

Alternativa por Terminal: `xattr -dr com.apple.quarantine "/Applications/HyperFrames Control.app"`.

Para que se instale sin ningún aviso hace falta un certificado **Developer ID** (Apple
Developer Program) y notarización. Tauri notariza solo si encuentra las variables
`APPLE_ID`, `APPLE_PASSWORD` y `APPLE_TEAM_ID`. Los certificados y contraseñas nunca van
al repositorio: se guardan en el llavero o como *secrets* de CI.

En Windows los instaladores tampoco están firmados: SmartScreen mostrará
"Windows protegió tu PC" → **Más información → Ejecutar de todas formas**.

---

## Uso

> Guía completa, paso a paso y con capturas, en el **[manual de uso](docs/manual/README.md)**.

1. **Comprobación del sistema:** en el primer arranque, *System check* ejecuta
   `hyperframes doctor` y muestra qué falta (Node.js, FFmpeg, Chrome…). Para cada
   problema ofrece un arreglo en un clic (descargar Chrome), el comando para copiar o
   el enlace de instalación. Se repite en silencio en cada arranque y sigue disponible
   en la barra lateral.
2. **Crear un proyecto:** botón **+** de la barra lateral → **New project**. Ejecuta
   `hyperframes init` con nombre, ubicación, formato (horizontal, vertical o cuadrado;
   1080p, 1440p o 4K), plantilla de ejemplo y opciones (Tailwind, *skills* para agentes,
   arrancar el preview al terminar). También puede **empezar desde un vídeo o un audio**
   (`--video` / `--audio`), con lienzo de la misma forma que el clip y transcripción
   opcional con whisper. Mientras se crea, se ve el progreso.
3. **Arrastrar y soltar** sobre la ventana:
   - carpetas de proyecto: se añaden;
   - carpeta vacía: el proyecto se crea dentro (como `init .`);
   - otra carpeta: se usa como ubicación;
   - vídeo o audio: el proyecto empieza desde ese archivo.
4. **Añadir un proyecto existente:** icono de carpeta de la barra lateral → selector de carpetas nativo.
   Se puede renombrar (doble clic), abrir en Finder/Explorador o quitar de la lista
   (los archivos del disco no se tocan nunca).
5. **Open in…:** abre el proyecto en VS Code, Cursor, Windsurf, Zed, la terminal o
   **Claude Code** (abre una terminal en la carpeta y arranca `claude`). Solo aparecen
   las apps instaladas y el botón recuerda la última elegida.
6. **Preview:** *Start Preview* lanza `hyperframes preview` en la carpeta del proyecto.
   Cuando aparece la URL de Studio se activan **Open in Browser** y **Copy URL**.
   El puerto preferido se edita en la cabecera (por defecto 3002; si está ocupado, la
   CLI salta sola al siguiente libre).
7. **Check:** *Run Check* muestra **Passed / Failed** según el código de salida.
8. **Render:** elige calidad (`draft`, `looks`, `delivery`) y formato (`mp4`, `webm`,
   `mov`, `gif`). Hay barra de progreso con etapa, **Cancel Render**, y **Reveal Output**
   al terminar. El archivo se guarda en `<proyecto>/renders/<carpeta>_<fecha>_<hora>.<ext>`.
9. **Consola de logs:** pestañas *All / Preview / Check / Render / Errors*, búsqueda con
   resaltado, auto-scroll (se desactiva solo al subir) y botón de limpiar. Guarda
   como máximo 2.000 líneas por proyecto y canal.
10. **Procesos huérfanos:** el badge ámbar de la barra lateral cuenta procesos
   `hyperframes` que la app no lanzó. El panel permite **Kill** o **Kill All Orphans**.
11. **Tray / barra de menús:** el icono indica si hay un preview corriendo. El menú
   ofrece estado, *Start/Stop Preview* del proyecto activo, *Open Preview URL*,
   *Show Window* y *Quit & Stop All*.
12. **Settings** (`⌘,` / `Ctrl+,`): ruta manual del binario `hyperframes`, carpeta
   de Node opcional, fallback a npx, abrir el navegador al arrancar el preview,
   seguir en el tray al cerrar la ventana, y **Test CLI** (muestra binario, versión,
   Node y avisos).

---

## Cómo gestiona los procesos

### Resolución del PATH
Las apps GUI (sobre todo los `.app` de macOS lanzados desde Finder) heredan un PATH
mínimo, sin nvm, fnm, volta, Homebrew ni pnpm. Al arrancar, la app reconstruye el
PATH real:

- **macOS / Linux:** consulta la shell de login del usuario (`$SHELL -l -i -c`, con
  soporte para zsh, bash y fish).
- **Windows:** lee el `Path` de usuario y de sistema del registro.

En ambos casos añade como red de seguridad carpetas conocidas de nvm, fnm, volta,
pnpm, bun, Homebrew y scoop.

### Cierre del árbol completo de procesos
`hyperframes preview` y `render` lanzan hijos (Node, Chrome headless, FFmpeg; un
render puede superar los 30 procesos). Matar solo el PID padre deja puertos
bloqueados, así que:

- **macOS / Linux:** cada proceso arranca en su propio grupo (`process_group(0)`).
  Al detenerlo se manda `SIGTERM` al grupo y, si algo sigue vivo tras 5 s, `SIGKILL`.
  Antes de enviar ninguna señal se toma una instantánea de todos los descendientes
  (PID + hora de inicio), para alcanzar también a los que cambian de grupo (Chrome
  de puppeteer) sin matar nunca un PID reutilizado.
- **Windows:** `CREATE_NO_WINDOW` (sin ventanas de consola) más un **Job Object con
  `KILL_ON_JOB_CLOSE`** y `taskkill /T /F`. El Job Object garantiza que el árbol muere
  incluso si la app se cuelga.

### Al salir de la app
- *Quit & Stop All*, `⌘Q` o cerrar la ventana (con *close to tray* desactivado):
  la app retiene la salida hasta detener ordenadamente todos los procesos.
- `SIGTERM` / `SIGINT` / `SIGHUP` (Ctrl+C en `pnpm tauri dev`, cierre de sesión, `kill`):
  pasan por el mismo camino ordenado. Una segunda señal fuerza `SIGKILL` inmediato.
- **Limitación en macOS / Linux:** si la app muere de forma abrupta (`kill -9`, crash),
  sus procesos sobreviven. Aparecerán en el panel de huérfanos para matarlos desde allí.
  En Windows el Job Object los mata automáticamente.

### Detección de huérfanos
Se escanea la tabla de procesos (`sysinfo`) buscando la CLI **por tokens en posición
de entrada**, nunca por subcadena:

- el binario o script `hyperframes`;
- `hyperframes@…` tras `npx`, `npm exec` o `pnpm dlx`;
- scripts de `node_modules/hyperframes/dist/`;
- el Chrome de `~/.cache/hyperframes/`.

Así no cuentan como huérfanos procesos ajenos que solo mencionan "hyperframes" en
una ruta (un IDE abierto en este repo, la propia app, `grep hyperframes`…). Cada
cadena (`npm exec → node → chrome`) se muestra como **un** huérfano, con su número
de procesos, memoria, carpeta de trabajo, proyecto y puerto/URL si es un preview.
Antes de matar, cada objetivo se revalida con un escaneo nuevo (mismo PID **y** hora
de inicio).

**Helpers que se cierran solos.** Sin TTY, `hyperframes check` deja a propósito un
daemon `warmCheck.js` que mantiene un Chrome caliente unos 5 minutos (los checks
siguientes tardan unos 2 s en vez de unos 9 s). La app lo muestra aparte como
*Helper* y no lo cuenta en el badge.

---

## Solución de problemas

| Síntoma | Causa probable | Solución |
| --- | --- | --- |
| *HyperFrames CLI not found* | No hay `hyperframes` en el PATH y el fallback a npx está desactivado | `pnpm add -g hyperframes`, o activa el fallback, o indica la ruta en **Settings** |
| **Test CLI** avisa de la versión de Node | Node anterior a 22.19 | Actualiza Node, o indica en **Settings** una carpeta con un Node más nuevo |
| La app no encuentra `node` / `hyperframes` si la abres desde Finder, pero sí desde la terminal | El PATH viene de un archivo que la shell de login no carga | **Settings → Re-scan PATH**; si no basta, indica las rutas a mano |
| El preview tarda varios segundos en mostrar la URL | Se está usando npx, que consulta el registro de npm en cada arranque | Instala la CLI globalmente |
| Render: *FFmpeg not found* | Falta FFmpeg / FFprobe | `brew install ffmpeg` (macOS) o añádelo al PATH (Windows) |
| El preview usa otro puerto distinto del configurado | El puerto estaba ocupado; la CLI salta al siguiente libre | Revisa el panel de huérfanos: suele ser un preview que quedó vivo |
| Hay un badge ámbar de huérfanos | Previews o renders lanzados por un agente, otra terminal o un crash de la app | Panel de huérfanos → **Kill** o **Kill All Orphans** |
| Aparece un *Helper* (`warm check`) en el panel | Lo deja `hyperframes check` a propósito para acelerar el siguiente check | Nada que hacer: se cierra solo a los ~5 minutos |
| La ventana se cierra pero la app sigue corriendo | *Close to tray* está activado (por defecto) | Usa **Quit & Stop All** en el tray, o desactívalo en **Settings** |

## Limitaciones conocidas

- **macOS / Linux:** si la app muere de forma abrupta (`kill -9`, crash), sus procesos
  sobreviven y aparecen como huérfanos. Las salidas normales (Quit, ⌘Q, cerrar,
  Ctrl+C, `SIGTERM`) sí los detienen.
- **Windows:** el código compila, pero no se ha probado en una máquina Windows real.
- Los bundles **no están firmados** ni notarizados.
- El panel de huérfanos solo ve procesos del usuario actual; no puede matar procesos
  de otros usuarios.

---

## Arquitectura

```
src-tauri/src/
  lib.rs              Setup de Tauri, plugins, estado, hooks de salida y señales
  commands.rs         Superficie IPC (comandos invocables desde el frontend)
  cli_job.rs          Ejecuciones puntuales de la CLI (límite de tiempo, cierre del árbol, progreso por líneas)
  doctor.rs           Comprobación del sistema (`doctor --json`, `browser ensure`)
  launcher.rs         «Open in…»: detección y apertura de editores, terminales y Claude Code
  models.rs           DTOs compartidos y errores tipados ({ kind, message })
  env_resolver.rs     Resolución del PATH y del binario hyperframes
  storage.rs          Persistencia atómica en JSON (proyectos y ajustes)
  process_manager.rs  Ciclo de vida de preview/check/render, logs y URL
  process_tree.rs     Inspección y cierre del árbol de procesos (multiplataforma)
  orphan_scanner.rs   Detección y cierre de procesos hyperframes externos
  project_creator.rs  `hyperframes init`: validación, vídeo/audio, carpetas vacías, limpieza si falla
  tray.rs             Icono y menú del tray / barra de menús
src/
  services/tauri.ts   Wrappers IPC tipados y listeners de eventos
  types/index.ts      Interfaces TS que reflejan los DTOs de Rust
  hooks/              useProjects, useProcessEvents, useOrphans, useToasts, useSystemCheck, useFileDrop
  components/         Sidebar, ControlBar, LogConsole, OrphanPanel, SettingsModal, NewProjectModal,
                      SystemCheckModal, OpenWithButton, DropOverlay, …
docs/manual/          Manual de uso (Markdown + capturas)
scripts/manual-screenshots/  Genera las capturas del manual (backend simulado + Chrome headless)
```

**Eventos backend → frontend:** `process-status` (estado de cada proceso),
`process-log` (líneas de log agrupadas cada 60 ms) y `app-error` (errores de
acciones del tray).

**Datos persistidos:** `config.json` en el directorio de configuración de la app
(macOS: `~/Library/Application Support/com.hyperframescontrol.desktop/`). Si el
archivo se corrompe, se aparta como `config.json.corrupt-<timestamp>` y la app
arranca con valores por defecto.

---

## Tests

```bash
# Unitarios (rápidos, sin dependencias externas)
cargo test --manifest-path src-tauri/Cargo.toml

# End-to-end contra la CLI real (requieren un proyecto HyperFrames de prueba)
npx hyperframes init /tmp/hf-test --skip-skills
cd src-tauri
HF_TEST_PROJECT=/tmp/hf-test cargo test -- --ignored --nocapture preview_lifecycle
HF_TEST_PROJECT=/tmp/hf-test cargo test -- --ignored --nocapture check_and_render   # necesita FFmpeg
cargo test -- --ignored --nocapture scan_live_system           # lista los huérfanos actuales
cargo test -- --ignored --nocapture resolves_real_environment  # diagnóstico de PATH y CLI
```

> ⚠️ `kill_live_orphan_previews` **mata** todos los previews huérfanos de la máquina.
> Ejecútalo solo con servidores de prueba desechables.

**Ayuda de desarrollo** (solo en builds de debug): `HFC_DEV_AUTOSTART_PREVIEW=1 pnpm tauri dev`
arranca el preview del proyecto activo al iniciar. Sirve para probar el tray y la
limpieza al salir sin hacer clics.

**Comprobar el código de Windows desde macOS:**
`rustup target add x86_64-pc-windows-msvc` y luego
`cargo check --target x86_64-pc-windows-msvc`. Hace falta un `llvm-rc` en el PATH
para el script de build; para un simple `check` basta con un stub que cree el
archivo indicado en `/fo`.
