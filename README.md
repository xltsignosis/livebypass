# LiveBypass

LiveBypass es una aplicación de escritorio para Windows que permite grabar la pantalla y transmitir a YouTube, Twitch, TikTok o Kick. La interfaz se llama **Rust Studio**. Está escrita en Rust con egui y usa FFmpeg para capturar, codificar y enviar vídeo y audio.

## Funciones

- Transmisión por RTMP o RTMPS a una plataforma por sesión.
- Grabación local en MP4 con vídeo H.264 y audio AAC.
- Salida a 720p o 1080p en horizontal o vertical, con recorte opcional.
- Selección de 15, 24, 25, 30, 48, 50 o 60 FPS.
- Codificación por CPU con x264 o por GPU con NVIDIA NVENC.
- Audio del escritorio mediante WASAPI, micrófono y medidor de nivel.
- Cámara opcional en la esquina inferior derecha y vista previa a 10 FPS.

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

## Primera transmisión

1. Abre Rust Studio y elige la plataforma. YouTube y Twitch tienen un servidor preconfigurado. Para TikTok y Kick, pega la URL de emisión que proporciona tu cuenta.
2. Elige resolución, orientación y FPS. Puedes empezar con 720p a 30 FPS. Selecciona CPU si tu equipo no admite NVENC.
3. Activa el audio del escritorio o elige un micrófono. Si ambos están desactivados, la emisión será silenciosa.
4. Si quieres aparecer en pantalla, selecciona una cámara en el panel derecho. Pulsa **Ver antes de emitir** para comprobar el encuadre.
5. Usa **Grabar prueba** y después **Detener**. El MP4 se guarda junto al ejecutable. Puedes hacer esta prueba sin clave.
6. Introduce la clave de transmisión, pulsa **Iniciar directo** y comprueba la recepción en el panel de la plataforma. Pulsa **Detener** para finalizar.

La captura abarca todo el escritorio. Cierra ventanas privadas y desactiva las notificaciones antes de emitir. La clave se oculta en la interfaz y se pasa a FFmpeg como argumento del proceso. Evita compartir la línea de comandos mientras transmites.

## Pruebas

Después de compilar, ejecuta en PowerShell desde la raíz del proyecto:

```powershell
$env:Path = "$PWD\vendor\mingw64\bin;$env:Path"
cargo +stable-x86_64-pc-windows-gnu test --release --locked
```

Para incluir las pruebas de captura, grabación y envío a un receptor RTMP local, añade `-- --include-ignored` al comando de Cargo. Estas pruebas usan el escritorio, una salida de audio WASAPI, NVENC y el puerto local 19485. La cámara y el micrófono se simulan. No se transmite a cuentas externas.
