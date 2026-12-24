# LiveBypass

LiveBypass es una aplicación de escritorio para Windows actualmente en fase de desarrollo que permite grabar la pantalla y transmitir a YouTube, Twitch, TikTok o Kick. La interfaz se llama **Rust Studio**. Está escrita en Rust con egui y usa FFmpeg para capturar, codificar y enviar vídeo y audio.

## Funciones

- Transmisión por RTMP o RTMPS simultánea a un máximo de cuatro destinos con una sola codificación.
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

## Ajustar la cámara y ensayar

Selecciona una webcam o **Cámara de prueba** en el panel derecho. Pulsa **Editar cámara**, arrastra el interior del marco para moverlo o una de las cuatro esquinas para redimensionarlo. **Listo** oculta el marco. El vídeo de la cámara se recorta al centro en formato 16:9. Ajusta la posición antes de iniciar una sesión. Se conserva hasta cerrar el programa.

**Ensayar directo** captura y codifica el vídeo y el audio con los ajustes actuales. La salida se descarta en el equipo. No hace falta una clave, no se guarda un archivo y no se prueba la conexión a la plataforma. Pulsa **Detener** para volver a editar. Para abrir directamente el editor con el patrón de prueba, ejecuta `.\Studio\RustStudio.exe --ensayo`.

## Multistream

Marca las plataformas de destino y selecciona cada pestaña de **Configurar** para completar sus datos. Las casillas determinan dónde se emite. Las pestañas solo cambian el formulario. Las claves se mantienen en memoria durante la sesión y se borran al cerrar la aplicación.

La imagen, la orientación, el audio y los FPS son iguales para todos los destinos. FFmpeg codifica una vez y distribuye los paquetes mediante tee. El ancho de banda de subida aumenta con cada destino. A 720p y 30 FPS, cuatro destinos necesitan unos 12,5 Mbps de contenido más el tráfico de red. Verifica la recepción por separado en cada plataforma.

## Chat unificado

Para probar el panel sin cuentas, abre **Chat unificado** y pulsa **Probar mensajes**. El ensayo también muestra mensajes simulados si no hay un conector activo.

Para leer mensajes reales, usa [Social Stream Ninja](https://socialstream.ninja/docs/local-websocket-server-guide). Este programa externo captura los chats. Rust Studio consume un único flujo WebSocket y muestra plataforma, nombre y texto en orden de llegada.

1. Configura en SSApp las fuentes de chat de tus cuentas y comprueba que llegan mensajes en Social Stream Ninja.
2. Activa **Enable Dock to use and publish via API server** y **Send chat messages to API server**. Para trabajar en local, activa también **Enable Local Server** y comprueba el puerto.
3. En Rust Studio abre **Chat unificado**. Selecciona **Local** y el puerto de SSApp (3003 por defecto), o **Servidor de SSN** si elegiste el servicio alojado. Esta segunda opción usa el servidor externo de Social Stream Ninja.
4. Pega únicamente el ID de sesión de Social Stream Ninja y pulsa **Conectar chat**. No uses la clave RTMP. Comprueba el resultado con un mensaje real. El estado del conector indica la conexión WebSocket, sin confirmar el acceso a cada cuenta.
5. Usa **Desconectar** para cerrar el chat y borrar el historial local. El chat puede permanecer conectado entre emisiones.

## Primera transmisión

1. Abre Rust Studio y marca las plataformas. YouTube y Twitch tienen un servidor preconfigurado. Para TikTok y Kick, pega la URL de emisión que proporciona tu cuenta.
2. Elige resolución, orientación y FPS. Puedes empezar con 720p a 30 FPS. Selecciona CPU si tu equipo no admite NVENC.
3. Activa el audio del escritorio o elige un micrófono. Si ambos están desactivados, la emisión será silenciosa.
4. Si quieres aparecer en pantalla, selecciona una cámara en el panel derecho. Pulsa **Ver antes de emitir** para comprobar el encuadre.
5. Usa **Grabar prueba** y después **Detener**. El MP4 se guarda junto al ejecutable. Puedes hacer esta prueba sin clave.
6. Introduce la clave de cada destino, pulsa **Iniciar directo** y comprueba la recepción en el panel de la plataforma. Pulsa **Detener** para finalizar.

La captura abarca todo el escritorio. Cierra ventanas privadas y desactiva las notificaciones antes de emitir. La clave se oculta en la interfaz y se pasa a FFmpeg como argumento del proceso. Evita compartir la línea de comandos mientras transmites.

## Pruebas

Después de compilar, ejecuta en PowerShell desde la raíz del proyecto:

```powershell
$env:Path = "$PWD\vendor\mingw64\bin;$env:Path"
cargo +stable-x86_64-pc-windows-gnu test --release --locked
```

Para incluir las pruebas de captura, grabación y envío a cuatro receptores RTMP locales, añade `-- --include-ignored` al comando de Cargo. Estas pruebas usan el escritorio, una salida de audio WASAPI, NVENC y los puertos locales 19485 a 19488. La cámara y el micrófono se simulan. No se transmite a cuentas externas.

## Integración continua

Trabaja en la rama `updates`. Al subir cambios, [GitHub Actions](https://github.com/xltsignosis/livebypass/actions/workflows/updates.yml) comprueba en Windows el formato, las pruebas automáticas y la compilación de cada commit nuevo del envío. Las pruebas que necesitan captura o hardware se ejecutan localmente según la sección anterior.

Si todas las comprobaciones pasan y la revisión sigue siendo la punta de `updates`, el flujo actualiza `main` mediante avance rápido. Si las ramas divergen, integra primero los cambios de `main` en `updates`. Las solicitudes de cambios hacia cualquiera de las dos ramas solo ejecutan las verificaciones.
