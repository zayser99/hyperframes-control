# Manual de uso — HyperFrames Control

Guía paso a paso de la app: comprobación del sistema, crear y gestionar proyectos, preview,
check, render, consola de logs, procesos huérfanos, tray y ajustes.

> Las capturas usan proyectos de ejemplo (`/Users/demo/Videos/…`). Los logs que se ven
> son salida real de la CLI HyperFrames 0.10.15. Para instalar la app o compilarla,
> consulta el [README principal](../../README.md).

## Índice

1. [La ventana principal](#1-la-ventana-principal)
2. [Comprobación del sistema](#2-comprobación-del-sistema)
3. [Crear, añadir y gestionar proyectos](#3-crear-añadir-y-gestionar-proyectos)
4. [Preview](#4-preview)
5. [Check](#5-check)
6. [Render](#6-render)
7. [Consola de logs](#7-consola-de-logs)
8. [Procesos huérfanos](#8-procesos-huérfanos)
9. [Tray / barra de menús](#9-tray--barra-de-menús)
10. [Ajustes](#10-ajustes)
11. [Salir de la app](#11-salir-de-la-app)
12. [Atajos de teclado](#12-atajos-de-teclado)
13. [Regenerar las capturas](#13-regenerar-las-capturas)

---

## 1. La ventana principal

![Ventana principal con un proyecto seleccionado](images/project.png)

| Zona | Qué contiene |
| --- | --- |
| **Barra lateral** (izquierda) | Lista de proyectos con su punto de estado, botones **+** (nuevo proyecto) y de carpeta (añadir uno existente) y, abajo, **System check**, **Orphan processes** y **Settings**. |
| **Cabecera** | Nombre y ruta del proyecto activo (clic en la ruta para abrir la carpeta), el botón **Open in…** y el **puerto** del preview. |
| **Barra de control** | Botones de **Preview**, **Check** y **Render** con su estado. |
| **Consola** | Logs en tiempo real de los tres procesos, con pestañas y búsqueda. |

### Colores de estado

El punto junto a cada proyecto (y junto al estado del preview) resume lo que está pasando:

| Punto | Significado |
| --- | --- |
| 🟢 Verde | El preview está corriendo. |
| 🟡 Ámbar | Algo está arrancando, deteniéndose o en curso (un check o un render). |
| 🔴 Rojo | El último preview o render terminó con error. |
| ⚪ Gris | Nada en marcha. |

---

## 2. Comprobación del sistema

![Comprobación del sistema en el primer arranque](images/system-check.png)

La primera vez que abres la app aparece **System check**: comprueba que el equipo tiene
lo que HyperFrames necesita para crear, previsualizar y renderizar. Por debajo ejecuta
`hyperframes doctor --json` y tarda alrededor de un segundo.

- **Lista principal**: Node.js, FFmpeg, FFprobe, Chrome y espacio en disco, con la
  versión o la ruta encontrada.
- **Optional extras**: herramientas que solo hacen falta para funciones concretas, como
  whisper (transcribir voz), voces o música generadas en local, o Docker.
- **More details**: el resto de comprobaciones (CPU, memoria, caché…).

![Comprobación con problemas: falta FFmpeg](images/system-check-issues.png)

Si falta algo, la banda superior lo resume y cada fila trae su arreglo:

| Lo que ves | Qué hacer |
| --- | --- |
| Un comando (`brew install ffmpeg`…) | **Copy**, pégalo en una terminal y después pulsa **Check again**. Si dos filas se arreglan con el mismo comando, solo aparece una vez. |
| **Download now** / **Download Chrome** | Descarga el Chrome que usa el render (`hyperframes browser ensure`, ~100 MB), con el progreso al lado. Si no lo haces, el primer render lo descarga solo. |
| **Open install instructions** | Abre la página de instalación en el navegador. |
| **HyperFrames could not run** | No se encontró Node.js (ni `npx`). **Get Node.js** abre la página de descarga; si ya lo tienes en una ruta poco habitual, **Open Settings** permite indicarla. |

Después puedes volver a abrirla desde **System check** en la barra lateral. La app repite la
comprobación en silencio cada vez que arranca: un punto verde indica que todo está bien,
y una etiqueta ámbar **Fix**, que hay algo que arreglar.

---

## 3. Crear, añadir y gestionar proyectos

![Primer arranque, sin proyectos](images/welcome.png)

La primera vez la lista está vacía y hay dos caminos:

- **New project** (o el botón **+** junto a *Projects*): crea un proyecto desde cero.
- **Add existing folder** (o el icono de carpeta): añade un proyecto que ya tienes, la
  carpeta que contiene `index.html` o `hyperframes.json`. Si la carpeta no parece un
  proyecto, la app lo avisa con una banda ámbar, pero te deja añadirla igualmente.
- **Arrastrar y soltar** sobre la ventana: ver [más abajo](#arrastrar-y-soltar).

### Crear un proyecto nuevo

![Formulario New project](images/new-project.png)

La app ejecuta por ti `hyperframes init`, el mismo comando que usarías en la terminal.
Rellena:

| Campo | Qué hace |
| --- | --- |
| **Name** | Nombre del proyecto y de su carpeta. Admite espacios; no admite `/ \ : * ? " < > \|` ni empezar por `.` o `-`. |
| **Location** | Carpeta donde se creará. La flecha de debajo muestra la ruta final. La primera vez propone la carpeta de tu último proyecto; después, la última que usaste. |
| **Canvas** | Forma del vídeo: **Landscape** (16:9), **Portrait** (9:16, vertical para móvil y redes) o **Square** (1:1); y tamaño: **1080p**, **1440p** o **4K**. Al lado se ven los píxeles exactos. |
| **Start from → A template** | **Blank** (lienzo vacío, funciona sin internet) o uno de los ejemplos del *registry* de HyperFrames (*Warm grain*, *Swiss grid*, *Kinetic type*…), que se descargan. *Other* permite escribir el nombre de un ejemplo que no esté en la lista. |
| **Start from → A video or audio file** | Empieza desde un clip o una pista; ver [Empezar desde un vídeo o un audio](#empezar-desde-un-vídeo-o-un-audio). |
| **Add Tailwind CSS** | Añade soporte de Tailwind a la composición. |
| **Install the HyperFrames skills for AI agents** | Instala las *skills* de HyperFrames de forma global (`~/.claude/skills`, `~/.agents/skills`) para que agentes como Claude Code sepan editar el vídeo. Desactivado por defecto: no toca nada fuera del proyecto. |
| **Start preview when ready** | Arranca el preview en cuanto se crea el proyecto. |

Pulsa **Create project** (o `Enter`). En uno o dos segundos el proyecto aparece en la
lista, queda seleccionado y, si lo marcaste, su preview arranca. La app recuerda la
ubicación y las opciones para la próxima vez.

Equivale a este comando (con las opciones de la captura):

```bash
cd /Users/demo/Videos
hyperframes init summer-launch --non-interactive --resolution portrait --example warm-grain --skip-skills
```

Archivos que crea: `index.html` (la composición), `hyperframes.json`, `meta.json`,
`package.json`, y `AGENTS.md` / `CLAUDE.md` con instrucciones para agentes. Los
ejemplos añaden además `compositions/` y `assets/`.

![Error al crear: ejemplo inexistente](images/new-project-error.png)

Si algo falla, el formulario se queda abierto con el motivo que da la CLI, para que
corrijas y vuelvas a intentarlo. En la captura, un error tipográfico en el nombre del
ejemplo: la CLI responde con la lista de ejemplos disponibles. Si la creación falla, la
app **borra la carpeta a medio crear**, siempre que la haya creado ella. Tampoco crea
nada en una carpeta que ya existe con contenido: lo rechaza antes de empezar.

### Empezar desde un vídeo o un audio

![Proyecto desde un vídeo, con transcripción](images/new-project-video.png)

En **Start from**, elige **A video or audio file** y pulsa **Choose a file…**, o suelta el
archivo sobre la ventana. Formatos: vídeo **MP4, WebM, MOV**; audio **MP3, WAV, M4A**. La
app propone como nombre el del archivo.

- El archivo se **copia** dentro del proyecto y queda colocado en la línea de tiempo. El
  original no se toca.
- **Canvas → Match video** (solo con vídeo, activado por defecto): el lienzo toma la forma
  del clip, con 1080 px en el lado corto (un 4:3 da 1440×1080). También puedes forzar
  Landscape, Portrait o Square.
- **Transcribe the speech**: saca el texto y los tiempos de cada palabra con whisper, para
  subtítulos (`transcript.json`). **Language** fija el idioma; si lo dejas en automático,
  lo detecta.

> **La primera transcripción descarga cerca de 1 GB** (whisper y su modelo) y puede tardar
> unos minutos; las siguientes tardan segundos. Por eso viene desactivada. Sin
> transcripción, crear el proyecto tarda menos de un segundo.

![Creando el proyecto: progreso en vivo](images/new-project-progress.png)

Mientras se crea, el pie del formulario muestra lo que va haciendo la CLI
(*Transcribing…*, descargas…). El límite de tiempo es de 2 minutos (5 con npx), o de
30 minutos cuando hay transcripción.

Comando equivalente:

```bash
cd /Users/demo/Videos
hyperframes init interview --non-interactive --video /Users/demo/Movies/interview.mp4 --language es --skip-skills
```

### Arrastrar y soltar

![Soltando un vídeo sobre la ventana](images/drop-video.png)

Arrastra algo desde Finder (o el Explorador) sobre la ventana. Antes de soltar, la app
te dice qué va a hacer:

| Sueltas… | La app… |
| --- | --- |
| Una o varias **carpetas de proyecto** (con `index.html` o `hyperframes.json`) | Las añade a la lista y selecciona la última. |
| Una **carpeta vacía** | Abre *New project* para crear el proyecto **dentro de esa misma carpeta**, con su nombre. Equivale a `hyperframes init .` |
| Cualquier **otra carpeta** | Abre *New project* con esa carpeta como *Location*. |
| Un **vídeo o un audio** | Abre *New project* empezando desde ese archivo. Si el formulario ya está abierto, solo cambia el archivo. |
| Otra cosa | No hace nada y te explica qué se puede soltar. |

![Crear en una carpeta vacía](images/new-project-folder.png)

En el modo *carpeta vacía*, el nombre y la ubicación quedan fijados; **Change** vuelve a
la ubicación normal. Una carpeta que solo contiene archivos que el sistema crea por su
cuenta (`.DS_Store`, `Thumbs.db`) cuenta como vacía: la app los borra antes de empezar,
porque la CLI rechaza la carpeta si los encuentra. Si la creación falla, la carpeta se
conserva y la app la deja vacía otra vez.

### Gestionar proyectos

Al pasar el ratón sobre un proyecto aparecen sus acciones:

| Acción | Cómo |
| --- | --- |
| **Renombrar** | Doble clic sobre el nombre o icono de lápiz. `Enter` guarda, `Esc` cancela. Solo cambia el nombre en la app, no la carpeta. |
| **Abrir carpeta** | Icono de carpeta: la abre en Finder o en el Explorador. |
| **Quitar** | Icono de papelera. Pide confirmación y **detiene antes** cualquier preview, check o render de ese proyecto. Los archivos del disco no se tocan. |

### Abrir con otra app

![Menú Open with](images/open-with.png)

El botón **Open in…** de la cabecera abre la carpeta del proyecto en otra aplicación. El
botón principal usa la última que elegiste; la flecha muestra todas las que la app
encuentra en tu equipo:

| Tipo | Apps |
| --- | --- |
| Editores | VS Code, Cursor, Windsurf, Zed |
| Agente | **Claude Code**: abre una terminal en la carpeta del proyecto y arranca `claude` allí. Al salir de Claude, la terminal sigue abierta. |
| Terminal | Terminal (e iTerm si lo tienes) en macOS; Windows Terminal o el símbolo del sistema en Windows |
| Archivos | Finder / Explorador |

Solo aparecen las apps instaladas. Claude Code aparece si encuentra el comando `claude`
(en el `PATH`, o en `~/.claude/local` o `~/.local/bin`). Para que Claude sepa trabajar con
HyperFrames, marca **Install the HyperFrames skills for AI agents** al crear el proyecto;
de todos modos, `init` deja instrucciones en el `CLAUDE.md` del proyecto.

**Puerto del preview.** El campo *Port* de la cabecera fija el puerto preferido de ese
proyecto (1024–65535). Vacío significa el de la CLI, `3002`. Si el puerto está ocupado,
la CLI salta sola al siguiente libre y la app muestra la URL real.

La app recuerda los proyectos, el último proyecto activo y los ajustes entre sesiones.

---

## 4. Preview

![Preview en marcha con la URL de Studio](images/preview.png)

1. Pulsa **Start Preview**. El estado pasa a *Starting…* (ámbar) y la consola muestra el
   comando exacto que se ejecuta, en azul: `$ hyperframes preview --foreground …`.
2. Cuando la CLI publica la URL de Studio, el estado cambia a **Running** (verde) y
   aparecen la URL y el PID.
3. Desde ahí:
   - **Open in Browser** abre Studio en tu navegador.
   - El icono de copiar copia la URL.
   - **Restart** detiene y vuelve a lanzar el preview (útil tras cambiar el puerto).
   - **Stop Preview** lo detiene, con todos sus procesos hijos, y libera el puerto.

Si quieres que el navegador se abra solo al arrancar, actívalo en
[Ajustes](#10-ajustes) → *Open Studio in the browser when a preview starts*.

> Studio recarga solo cuando cambian los archivos del proyecto: no hace falta reiniciar
> el preview al editar.

---

## 5. Check

**Run Check** ejecuta `hyperframes check`, que valida el proyecto: lint, runtime, layout,
movimiento, contraste, audio… Puede usarse con el preview en marcha.

![Check aprobado](images/check-passed.png)

Al terminar aparece una insignia con el resultado y la duración:

- **Passed** (verde): el check terminó con código 0. Puede haber *avisos* (⚠) o
  *informativos* (ℹ) que no bloquean.
- **Failed** (rojo): hay al menos un error (✗). La consola dice cuál y propone el arreglo.

![Check fallido por contraste insuficiente](images/check-failed.png)

En este ejemplo el título no tiene contraste suficiente (`1.21:1`, hace falta `3:1`) y
la CLI sugiere un color (`Try rgb(90,90,90)`). Además avisa de un clip que dura más
que la composición. Al final del informe aparece la ruta del reporte completo en JSON.

Un check fallido **no** pone el proyecto en rojo: es un resultado de validación, no un
fallo de la app. Mientras corre, el botón ✕ junto a él lo cancela.

> La primera vez, el check tarda más porque arranca Chrome. Después la CLI deja un
> *helper* (`warm check`) unos 5 minutos para que los siguientes tarden ~2 s. Ver
> [Procesos huérfanos → Helpers](#helpers).

---

## 6. Render

### Opciones

| Calidad | Para qué |
| --- | --- |
| `draft` | Iterar rápido: baja calidad, muy veloz. |
| `looks` | Revisión normal (opción por defecto). |
| `delivery` | Entrega final, máxima calidad. |

Formatos: **MP4**, **WebM**, **MOV** y **GIF**. La app recuerda la última calidad y el
último formato elegidos.

El archivo se guarda en la carpeta `renders/` dentro del proyecto, con fecha y hora en el
nombre para no sobrescribir nunca un render anterior:

```
<proyecto>/renders/<nombre-carpeta>_AAAA-MM-DD_HH-MM-SS.<ext>
```

### Durante el render

![Render en curso al 47 %](images/render-progress.png)

La barra de progreso muestra el porcentaje y la etapa actual (*Compile*, *Extract video*,
*Start browsers*, *Capture 145/300*, *Encode*, *Assemble*…).

**Cancel Render** detiene el render y **todos** sus procesos: un render arranca varios
Chrome en paralelo y FFmpeg, y pueden ser más de 30 procesos. No quedan restos.

### Al terminar

![Render terminado con Reveal Output](images/render-done.png)

La insignia **Rendered** indica que salió bien. **Reveal Output** muestra el archivo
en Finder o en el Explorador.

### Si el render falla

![Render fallido: estado de error y pestaña Errors](images/render-error.png)

El proyecto se pone en **rojo**, la insignia dice **Render failed** y al lado aparece el
motivo resumido. El detalle completo está en la consola; la pestaña **Errors** ayuda a
encontrarlo. En el ejemplo, la composición no tiene duración (`Composition has zero
duration`): falta el atributo `data-duration` del elemento raíz.

> El render necesita **FFmpeg**. Si falta, el error lo dice explícitamente
> (`FFmpeg not found`). En macOS: `brew install ffmpeg`.

---

## 7. Consola de logs

![Búsqueda en la consola con resaltado](images/log-search.png)

| Elemento | Uso |
| --- | --- |
| **Pestañas** | *All* mezcla todo en orden; *Preview*, *Check* y *Render* filtran por proceso; *Errors* muestra solo líneas de error. El número es el total de líneas. |
| **Search logs** | Filtra las líneas que contienen el texto y lo resalta. Sin distinguir mayúsculas. |
| **Auto-scroll** (flecha verde) | Sigue la última línea. Se desactiva solo si subes para leer y se reactiva al volver abajo o al pulsarla. |
| **Papelera** | Limpia la pestaña actual (o todo, desde *All* o *Errors*). Solo borra la vista, no afecta a los procesos. |

Colores de las líneas:

- **Azul**: mensajes de la propia app (el comando lanzado, `✓ Finished`, `✗ Failed`,
  `Stopping process tree…`).
- **Ámbar**: salida de error estándar (stderr) de la CLI.
- **Rojo**: líneas que mencionan un error (`✗`, `error`, `failed`…).

> **A tener en cuenta:** la CLI escribe en stderr también mensajes normales de progreso
> (por ejemplo, `[hyperframes] check: …` o `Checking browser...`). Por eso *Errors*
> puede tener líneas aunque todo haya ido bien, y resúmenes como `0 error(s)` salen en
> rojo. El resultado fiable es la insignia (*Passed*, *Rendered*, …).

Se guardan como máximo 2.000 líneas por proyecto y proceso; las más antiguas se descartan.

---

## 8. Procesos huérfanos

Un **huérfano** es un proceso `hyperframes` que **no lanzó esta app**: un preview que
dejó un agente de IA, otra terminal, o la propia app si se cerró de golpe. Los previews
huérfanos siguen ocupando su puerto.

![Badge de huérfanos en la barra lateral](images/orphans-badge.png)

La app los busca sola (cada 30 s; cada 10 s con el panel abierto). Si hay alguno, en
**Orphan processes** aparece un número ámbar. Clic para abrir el panel:

![Panel de procesos huérfanos](images/orphans.png)

Cada entrada muestra:

- **Tipo** (*preview*, *check*, *render*, *chrome*…), PID, número de procesos del árbol,
  memoria y tiempo encendido.
- El **comando** completo (pasa el ratón para verlo entero).
- La **carpeta** donde corre y, si coincide con uno de tus proyectos, su nombre.
- En previews, el **puerto**: clic para abrir esa URL en el navegador.

Acciones:

- **Kill**: detiene ese proceso y todo su árbol, sin confirmación.
- **Kill All Orphans**: detiene todos los de la sección *Orphans*, previa confirmación.
- **Refresh**: vuelve a escanear al momento.

Antes de matar nada, la app comprueba otra vez que el proceso sigue siendo el mismo
(mismo PID y misma hora de inicio). Así nunca mata un proceso distinto que haya
reutilizado el PID.

> Revisa el comando antes de pulsar **Kill**: si un agente está trabajando con ese
> preview, lo interrumpirás.

### Helpers

La sección **Helpers** lista procesos que la CLI deja a propósito y que **se cierran
solos**, como el `warm check`, que mantiene un Chrome preparado unos 5 minutos para
acelerar el siguiente check. No cuentan en el número ámbar (se ven en gris) y no hace
falta matarlos, aunque se puede.

---

## 9. Tray / barra de menús

La app pone un icono en la barra de menús (macOS) o en la bandeja del sistema (Windows).
El icono es un marco con un ▶; cuando hay un preview corriendo, aparece un **punto**
(verde en Windows).

Menú del icono:

```
Preview: Running (launch-film)        ← estado (no clicable)
─────────────────────────────────
Stop Preview — launch-film            ← o "Start Preview — …"
Open Preview URL
─────────────────────────────────
Show Window
─────────────────────────────────
Quit & Stop All
```

| Opción | Qué hace |
| --- | --- |
| **Start / Stop Preview — proyecto** | Arranca o detiene el preview del proyecto activo (el último seleccionado). |
| **Open Preview URL** | Abre Studio en el navegador. Desactivada si no hay preview. |
| **Show Window** | Muestra la ventana si estaba oculta o minimizada. |
| **Quit & Stop All** | Detiene todos los procesos de la app y la cierra. |

Cómo abrirlo: en **macOS**, clic en el icono. En **Windows**, clic derecho para el menú
y clic izquierdo para mostrar la ventana.

**Cerrar la ventana no cierra la app** (opción por defecto): se oculta y los previews
siguen corriendo. Para volver, usa *Show Window* o, en macOS, haz clic en el icono del
Dock. Se puede cambiar en [Ajustes](#10-ajustes) → *Window*.

Si una acción del tray falla (por ejemplo, arrancar el preview sin proyectos), la ventana
se abre y muestra el error en una notificación.

---

## 10. Ajustes

Se abren con **Settings** en la barra lateral o con `⌘,` (macOS) / `Ctrl+,` (Windows).

![Ajustes con el resultado de Test CLI](images/settings.png)

### HyperFrames CLI

| Ajuste | Para qué |
| --- | --- |
| **Binary path override** | Ruta manual al ejecutable `hyperframes`. Vacío = buscarlo en el PATH. |
| **Node bin directory** | Carpeta de un Node concreto (por ejemplo, de nvm) si el del sistema es antiguo. |
| **Fall back to npx** | Si no hay CLI instalada, usar `npx --yes hyperframes@latest`. Funciona sin instalar nada, pero cada arranque es más lento. |

### Preview y Window

- **Open Studio in the browser when a preview starts**: abre el navegador automáticamente.
- **Keep running in the tray when the window is closed**: ver [Tray](#9-tray--barra-de-menús).

### Detected environment

Muestra de dónde sacó la app el PATH (normalmente *login shell*, el mismo que tu
terminal), qué Node y qué CLI va a usar, y la lista de carpetas del PATH. Usa
**Re-scan PATH** si acabas de instalar algo y la app aún no lo ve.

### Test CLI

Ejecuta la CLI de verdad y muestra versión, binario, origen y Node. Si algo falla (CLI no
encontrada, Node anterior a 22.19, uso de npx…), lo indica con un aviso y una
explicación. **Es lo primero que conviene probar si algo no arranca.**

Los cambios se aplican al pulsar **Save**.

---

## 11. Salir de la app

Con **Quit & Stop All** (tray), `⌘Q`, o cerrando la ventana con *close to tray*
desactivado, la app detiene ordenadamente **todos** sus procesos antes de salir: los
previews liberan su puerto y los renders en curso se cancelan.

Si la app se cierra de forma abrupta (un cuelgue, o forzar la salida desde el Monitor de
Actividad):

- En **macOS**, sus procesos pueden seguir vivos. La próxima vez que abras la app los
  verás como [huérfanos](#8-procesos-huérfanos) y podrás matarlos desde allí.
- En **Windows** se cierran automáticamente con la app.

---

## 12. Atajos de teclado

| Atajo | Acción |
| --- | --- |
| `⌘,` / `Ctrl+,` | Abrir ajustes |
| `Esc` | Cerrar el panel de huérfanos o cancelar un renombrado |
| `Enter` | Guardar el nombre o el puerto que estás editando |
| `⌘Q` (macOS) | Salir deteniendo todo |

---

## 13. Regenerar las capturas

Las imágenes de este manual se generan desde la interfaz real de la app, con el backend
simulado (`@tauri-apps/api/mocks`) y logs reales de la CLI. Si cambia la interfaz:

```bash
node scripts/manual-screenshots/capture.mjs              # todas
node scripts/manual-screenshots/capture.mjs settings     # solo algunas
```

El script arranca Vite si no está corriendo y usa Chrome en modo headless (`$CHROME_PATH`,
el que guarda HyperFrames en `~/.cache/hyperframes`, o Google Chrome). Las escenas
están definidas en `scripts/manual-screenshots/harness.tsx`.
