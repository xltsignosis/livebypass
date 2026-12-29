# LiveBypass

LiveBypass es una aplicación de escritorio para Windows actualmente en fase de desarrollo que permite grabar la pantalla y transmitir a YouTube, Twitch, TikTok o Kick. La interfaz se llama **Rust Studio**. Está escrita en Rust con egui y usa FFmpeg para capturar, codificar y enviar vídeo y audio.

## Funciones

- Transmisión por RTMP o RTMPS simultánea a un máximo de cuatro destinos con una codificación por formato de vídeo.
- Chat de solo lectura con los últimos 150 mensajes de las cuatro plataformas en un panel.
- Grabación local en MP4 con vídeo H.264 y audio AAC.
- Salida a 720p o 1080p en horizontal o vertical, con recorte opcional.
- Selección de 15, 24, 25, 30, 48, 50 o 60 FPS.
- Codificación por CPU con x264 o por GPU con NVIDIA NVENC.
- Audio del escritorio mediante WASAPI, micrófono y medidor de nivel.
- Cámara con posición y tamaño ajustables en la vista previa. La vista previa sigue los FPS seleccionados para la salida. La fluidez de la webcam también depende de su frecuencia de captura.

## Compilar en Windows

Necesitas Windows de 64 bits, PowerShell, Git, rustup, WinGet y tar. Los comandos siguientes descargan las herramientas de compilación de WinLibs y FFmpeg en la carpeta local `vendor`. Ejecuta cada paso desde PowerShell.

```powershell
git clone https://github.com/xltsignosis/livebypass.git
cd livebypass
rustup toolchain install stable-x86_64-pc-windows-gnu
New-Item -ItemType Directory -Force vendor | Out-Null
winget download --id BrechtSanders.WinLibs.POSIX.UCRT -e --source winget --download-directory .\vendor
winget download --id Gyan.FFmpeg.Essentials -e --source winget --download-directory .\vendor
powershell -ExecutionPolicy Bypass -File .\build.ps1
.\Studio\RustStudio.exe
```

El script extrae las herramientas, compila con las versiones de Cargo.lock y coloca RustStudio.exe y ffmpeg.exe en la carpeta `Studio`. Mantén ambos archivos juntos. Si ya tienes los ZIP, puedes colocarlos directamente en `vendor` con nombres que empiecen por WinLibs y FFmpeg.

## Panel de control

En **Estudio** se eligen la fuente, la cámara, el audio y la calidad. **Destinos** permite configurar las plataformas y el doble lienzo. **Chat** reúne los mensajes. Los botones de ensayo, grabación y revisión permanecen en la barra superior.

**Revisar directo** muestra los destinos, el formato y la subida estimada. Comprueba que estén completos los datos de emisión y que la ventana seleccionada siga disponible. Avisa cuando el audio está desactivado, hay una cámara de prueba o la imagen de la fuente parece negra durante dos segundos. Es una comprobación local, sin validar las claves con las plataformas. Solo **Confirmar e iniciar directo** comienza el envío.

## Escenas y transiciones

1. Abre **Escenas** antes de ensayar, grabar o emitir. **+ Escena** crea un cartel de pausa. **Duplicar** copia la configuración actual. Puedes preparar hasta nueve escenas.
2. Cambia el nombre y elige **Captura** o **Cartel**. Para el cartel, escribe un texto breve, selecciona un color y pulsa **Actualizar vista del cartel**. En **Estudio** elige una fuente y ajusta la cámara para cada orientación. La selección del micrófono y del audio del sistema es común a todas las escenas.
3. Pulsa **Guardar escenas en este equipo** para conservar la colección en `%LOCALAPPDATA%\LiveBypass\escenas.json`. Se cargará al iniciar. Las ventanas requieren volver a seleccionarlas. El archivo no incluye las claves de emisión.
4. Con dos o más escenas, pulsa **Ensayar** y cambia de escena con los botones del panel o con **Ctrl + 1** a **Ctrl + 9** mientras Rust Studio tenga el foco y no estés escribiendo. Lo mismo funciona durante una grabación o un directo. Puedes elegir **Corte**, **Fundido** o **Paso a negro** y ajustar la duración de los fundidos entre 150 y 1500 ms.
5. La escena de pausa mantiene el audio. El mezclador prepara la nueva imagen sin reiniciar la salida. Si ambas escenas usan la misma cámara física, puede mantenerse el último fotograma mientras se vuelve a abrir la cámara. Si la fuente falla, la salida pasa a negro y puedes elegir otra escena.

Para abrir el panel con una escena de pausa adicional cuando solo hay una escena, ejecuta `.\Studio\RustStudio.exe --escenas`.

### Cuenta atrás y borde de cámara

En **Escenas → Cartel**, activa **Cuenta atrás**. Elige una duración de 1 segundo a 99 minutos y 59 segundos y escribe el mensaje final. Pulsa **Actualizar vista del cartel** para probarlo. La cuenta empieza de nuevo al iniciar una sesión o volver a la escena. Cuando termina, el mensaje sustituye al reloj y al título. Tú decides cuándo pasar a la siguiente escena.

En **Estudio → Cámara**, selecciona una cámara y ajusta **Borde** entre 0 y 16 píxeles. El color y el grosor se aplican a ambos formatos de esa escena. Elige 0 para ocultarlo. Pulsa **Guardar escenas en este equipo** en **Escenas** para conservar ambos ajustes.

## Nitidez de la imagen

La vista previa se adapta al espacio del panel y a la escala de Windows. Para inspeccionar la imagen sin una reducción previa, activa **Vista previa a resolución completa** en **Estudio**. Con un lienzo horizontal a 1080p recibirás 1920 × 1080 píxeles en el panel. La interfaz ajusta la imagen al área visible. Esta opción requiere más memoria y procesamiento. Durante la sesión se mantienen las dimensiones establecidas al arrancar.

El MP4 se graba con calidad constante (CRF 18 en x264 o QP 18 en NVENC). Su tamaño depende del contenido. El directo conserva el límite de bitrate de la configuración de salida. Si capturas una ventana pequeña o una cámara de baja resolución, aumentar la salida no recupera el detalle original.

## Ajustar la cámara y ensayar

Selecciona una webcam o **Cámara de prueba** en la pestaña **Estudio**. Pulsa **Editar cámara**, arrastra el interior del marco para moverlo o una de las cuatro esquinas para redimensionarlo. El marco se alinea con los bordes y el centro. Mantén Mayús al arrastrar para desactivar el ajuste. Usa las flechas para moverlo con precisión o Mayús y las flechas para dar pasos más grandes. **Listo** oculta el marco. El vídeo de la cámara se recorta al centro en formato 16:9. Ajusta la posición antes de iniciar una sesión. Se conserva hasta cerrar el programa.

**Ensayar** captura y codifica el vídeo y el audio con los ajustes actuales. La salida se descarta en el equipo. No hace falta una clave, no se guarda un archivo y no se prueba la conexión a la plataforma. Pulsa **Detener** para volver a editar. Para abrir directamente el editor con el patrón de prueba, ejecuta `.\Studio\RustStudio.exe --ensayo`.

## Multistream

Marca las plataformas de destino y selecciona cada pestaña de **Configurar** para completar sus datos. Las casillas determinan dónde se emite. Las pestañas solo cambian el formulario. Las claves se mantienen en memoria durante la sesión y se borran al cerrar la aplicación.

De forma predeterminada todos los destinos comparten imagen y audio. FFmpeg distribuye los paquetes mediante tee e intenta recuperar hasta tres veces los errores de conexión recuperables durante el multistream. El ancho de banda de subida aumenta con cada destino. A 720p y 30 FPS, cuatro destinos necesitan unos 12,5 Mbps de contenido más el tráfico de red. Verifica la recepción por separado en cada plataforma.

## Dos lienzos y una captura

1. En **Fuente**, selecciona el escritorio o una ventana visible de Windows. Al cambiar de fuente se abre la vista previa. Para ventanas se usa Windows Graphics Capture mediante el filtro gfxcapture de FFmpeg. Si no llega imagen, prueba **Captura compatible (GDI)**. Las ventanas protegidas pueden bloquear la captura. Comprueba la vista previa y evita minimizar la fuente. El audio del escritorio incluye todas las aplicaciones.
2. Para emitir con dos formatos simultáneos activa **Doble lienzo**. Pulsa el botón de cada destino para alternar entre horizontal (16:9) y vertical (9:16). TikTok empieza en vertical. Asigna al menos un destino a cada formato.
3. Alterna entre **Horizontal** y **Vertical** para colocar la cámara por separado. El recorte central solo afecta al formato vertical.
4. Pulsa **Ensayar** para comprobar ambos encuadres juntos. **Grabar** guarda únicamente el lienzo seleccionado. El ensayo no envía vídeo a la red.
5. Comprueba los FPS de codificación y la estimación de subida. El segundo formato necesita otro codificador. Si los FPS bajan, prueba 720p a 30 FPS o un único formato.

## Chat unificado

Para probar el panel sin cuentas, abre **Chat** y pulsa **Probar mensajes**. El ensayo también muestra mensajes simulados si no hay un conector activo.

Para leer mensajes reales, usa [Social Stream Ninja](https://socialstream.ninja/docs/local-websocket-server-guide). Este programa externo captura los chats. Rust Studio consume un único flujo WebSocket y muestra plataforma, nombre y texto en orden de llegada.

1. Configura en SSApp las fuentes de chat de tus cuentas y comprueba que llegan mensajes en Social Stream Ninja.
2. Activa **Enable Dock to use and publish via API server** y **Send chat messages to API server**. Para trabajar en local, activa también **Enable Local Server** y comprueba el puerto.
3. En Rust Studio abre **Chat**. Selecciona **Local** y el puerto de SSApp (3003 por defecto), o **Servidor de SSN** si elegiste el servicio alojado. Esta segunda opción usa el servidor externo de Social Stream Ninja.
4. Pega únicamente el ID de sesión de Social Stream Ninja y pulsa **Conectar chat**. No uses la clave RTMP. Comprueba el resultado con un mensaje real. El estado del conector indica la conexión WebSocket, sin confirmar el acceso a cada cuenta.
5. Usa **Desconectar** para cerrar el chat y borrar el historial local. El chat puede permanecer conectado entre emisiones.

## Primera transmisión

1. Abre Rust Studio y marca las plataformas en **Destinos**. YouTube y Twitch tienen un servidor preconfigurado. Para TikTok y Kick, pega la URL de emisión que proporciona tu cuenta.
2. Elige resolución, orientación y FPS. Puedes empezar con 720p a 30 FPS. Selecciona CPU si tu equipo no admite NVENC.
3. Activa el audio del escritorio o elige un micrófono. Si ambos están desactivados, la emisión será silenciosa.
4. Si quieres aparecer en pantalla, selecciona una cámara en la pestaña **Estudio**. Pulsa **Activar vista previa** para comprobar el encuadre.
5. Usa **Grabar** y después **Detener**. El MP4 se guarda junto al ejecutable. Puedes hacer esta prueba sin clave.
6. Introduce la clave de cada destino, pulsa **Revisar directo**, revisa los avisos, elige **Confirmar e iniciar directo** y comprueba la recepción en el panel de la plataforma. Pulsa **Detener** para finalizar.

La captura usa el escritorio completo de forma predeterminada. Cierra ventanas privadas y desactiva las notificaciones antes de emitir. La clave se oculta en la interfaz y se pasa a FFmpeg como argumento del proceso. Evita compartir la línea de comandos mientras transmites.

## Pruebas

Después de compilar, ejecuta en PowerShell desde la raíz del proyecto:

```powershell
$env:Path = "$PWD\vendor\mingw64\bin;$env:Path"
cargo +stable-x86_64-pc-windows-gnu test --release --locked
```

Ejecuta `pwsh -File .\test-window.ps1` para comprobar la captura sobre dos ventanas de color temporales y un ensayo local.

Para incluir las pruebas de captura, grabación y envío a cuatro receptores RTMP locales, añade `-- --include-ignored` al comando de Cargo. Estas pruebas usan el escritorio, una salida de audio WASAPI, NVENC y los puertos locales 19485 a 19488. La cámara y el micrófono se simulan. No se transmite a cuentas externas.

## Integración continua

Trabaja en la rama `updates`. Al subir cambios, [GitHub Actions](https://github.com/xltsignosis/livebypass/actions/workflows/updates.yml) comprueba en Windows el formato, las pruebas automáticas y la compilación de cada commit nuevo del envío. Las pruebas que necesitan captura o hardware se ejecutan localmente según la sección anterior.

Si todas las comprobaciones pasan y la revisión sigue siendo la punta de `updates`, el flujo actualiza `main` mediante avance rápido. Si las ramas divergen, integra primero los cambios de `main` en `updates`. Las solicitudes de cambios hacia cualquiera de las dos ramas solo ejecutan las verificaciones.
