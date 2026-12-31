# LiveBypass

LiveBypass es una aplicación de escritorio para Windows actualmente en fase de desarrollo que permite grabar la pantalla y transmitir a YouTube, Twitch, TikTok o Kick. La interfaz se llama **Rust Studio**. Está escrita en Rust con egui y usa FFmpeg para capturar, codificar y enviar vídeo y audio.

## Funciones

- Transmisión por RTMP o RTMPS simultánea a un máximo de cuatro destinos con una codificación compartida por formato de vídeo a calidad normal.
- Chat de solo lectura con los últimos 150 mensajes de las cuatro plataformas en un panel.
- Grabación local en MP4 fragmentado con vídeo H.264 y audio AAC. Copia opcional del directo sin otra codificación.
- Salida a 720p o 1080p en horizontal o vertical, con recorte opcional.
- Selección de 15, 24, 25, 30, 48, 50 o 60 FPS.
- Codificación por CPU con x264 o por GPU con NVIDIA NVENC.
- Mezclador de escritorio, micrófono y vídeo con controles en directo, medidores independientes y filtro de voz.
- Hasta ocho capas por escena entre el fondo y la cámara, con posición y tamaño propios para cada orientación.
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

### Protección del directo

Al pulsar **Detener**, cerrar la ventana o usar Alt + F4 durante una emisión o grabación, confirma **Finalizar** o **Finalizar y salir**. Pulsa **Continuar sesión** o Esc para cancelar. El ensayo termina sin confirmación. Un cierre forzado del proceso queda fuera de esta protección.

**Diagnóstico** en la barra inferior muestra los últimos 150 eventos en memoria, con el tiempo desde la apertura de Rust Studio. Incluye fallos del codificador, cambios de fuente, pérdidas de audio y reintentos por destino. Los mensajes de FFmpeg se clasifican con descripciones fijas para evitar registrar claves, rutas o servidores. Algunos servicios rechazan conexiones sin indicar el motivo. Revisa también el panel de la plataforma.

**Atajos** en la barra inferior permite activar combinaciones globales de Windows para las escenas 1 a 9 y el silencio del micrófono. Están desactivadas inicialmente. Los valores sugeridos son Ctrl + Alt + 1 a 9 y Ctrl + Alt + M. Elige los modificadores compartidos y una letra o número por acción. **Sin tecla** deshabilita una acción. Pulsa **Aplicar y guardar** y cambia las combinaciones que aparezcan como **Ocupado**. Se guardan en `%LOCALAPPDATA%\LiveBypass\atajos.json`. Mientras estén activas funcionan incluso en otras aplicaciones.

## Escenas y transiciones

1. Abre **Escenas** antes de ensayar, grabar o emitir. **+ Escena** crea un cartel de pausa. **Duplicar** copia la configuración actual. Puedes preparar hasta nueve escenas.
2. Cambia el nombre y elige **Captura** o **Cartel**. Para el cartel, escribe un texto breve, selecciona un color y pulsa **Actualizar vista del cartel**. En **Estudio** elige una fuente y ajusta la cámara para cada orientación. La selección del micrófono y del audio del sistema es común a todas las escenas.
3. Pulsa **Guardar escenas en este equipo** para conservar la colección en `%LOCALAPPDATA%\LiveBypass\escenas.json`. Se cargará al iniciar. Las ventanas requieren volver a seleccionarlas. El archivo no incluye las claves de emisión.
4. Con dos o más escenas, pulsa **Ensayar** y cambia de escena con los botones del panel o con **Ctrl + 1** a **Ctrl + 9** mientras Rust Studio tenga el foco y no estés escribiendo. Lo mismo funciona durante una grabación o un directo. Puedes elegir **Corte**, **Fundido** o **Paso a negro** y ajustar la duración de los fundidos entre 150 y 1500 ms.
5. La escena de pausa mantiene el audio. El mezclador prepara la nueva imagen sin reiniciar la salida. Si ambas escenas usan la misma cámara física, puede mantenerse el último fotograma mientras se vuelve a abrir la cámara. Si se interrumpe la captura durante el directo, el mezclador muestra **Volvemos pronto** en ambos formatos mientras intenta recuperar la imagen. Puedes elegir otra escena. El audio sigue activo. Una ventana que sigue enviando fotogramas negros puede no activar esta protección.

Para abrir el panel con una escena de pausa adicional cuando solo hay una escena, ejecuta `.\Studio\RustStudio.exe --escenas`.

### Cuenta atrás y efectos de cámara

En **Escenas → Cartel**, activa **Cuenta atrás**. Elige una duración de 1 segundo a 99 minutos y 59 segundos y escribe el mensaje final. Pulsa **Actualizar vista del cartel** para probarlo. La cuenta empieza de nuevo al iniciar una sesión o volver a la escena. Cuando termina, el mensaje sustituye al reloj y al título. Tú decides cuándo pasar a la siguiente escena.

En **Estudio → Cámara**, selecciona una cámara y elige **Rectangular**, **Redondeada** o **Circular**. La máscara circular recorta el centro de la imagen. Puedes activar **Sombra suave** y ajustar el color y grosor del **Borde** entre 0 y 16 píxeles. Elige 0 para ocultarlo. Los efectos se aplican a ambos formatos de esa escena. Pulsa **Guardar escenas en este equipo** en **Escenas** para conservar los ajustes.

### Importar escenas de OBS Studio

1. Abre **Escenas → Importar desde OBS**. Selecciona una colección local, arrastra el archivo JSON exportado desde OBS Studio o pega su ruta.
2. Indica el ancho y alto del lienzo original en píxeles y pulsa **Revisar colección**. Selecciona las escenas y pulsa **Añadir seleccionadas**. La colección actual conserva sus escenas y admite nueve en total.
3. Revisa las escenas en **Estudio**. Vuelve a elegir la pantalla, ventana o juego que quieras capturar. Revisa la posición de la cámara y el recorte en ambos formatos. Pulsa **Guardar escenas en este equipo** para conservar la colección.

La importación conserva nombres y orden, aproxima la posición de una cámara DirectShow y convierte color y texto estático en un cartel cuando no hay captura. Si el dispositivo no coincide, tendrás que elegirlo. No se importan audio, claves, destinos, filtros, grupos, escenas anidadas, navegadores ni archivos multimedia. Una escena sin fuentes compatibles se ofrece como cartel negro. La colección original de OBS queda intacta.

## Fuentes por escena

En **Escenas**, selecciona una escena y baja hasta **Fuentes de la escena**. Elige **Cartel** con el texto vacío si prefieres un fondo de color sin compartir el escritorio. Las capas se dibujan en el orden de la lista, desde el fondo hacia la cámara. El mensaje destacado se coloca encima.

- **Imagen** acepta PNG, JPG, BMP y WebP. **Vídeo** admite MP4, MOV, MKV, WebM, AVI y M4V. Pulsa **Elegir archivo**, arrastra un archivo local o pega su ruta. Los archivos se ajustan al recuadro conservando sus proporciones.
- **Texto** muestra una línea de hasta 100 caracteres con color personalizable. **Color** añade un rectángulo que puedes usar como fondo de un título.
- **Web / ventana** captura una ventana de Windows. Abre la web en una ventana independiente del navegador y selecciónala. Se incluye la interfaz de esa ventana y todo lo que muestre después. No la minimices. Algunas aplicaciones con aceleración gráfica pueden aparecer negras. La URL y la ventana no se guardan y debes volver a seleccionarla al abrir el programa.

Selecciona una capa para cambiar su nombre, visibilidad, orden, opacidad, posición y tamaño. Usa el selector de orientación en la vista previa para editar cada formato. Pulsa **Aplicar a la vista** y después **Guardar escenas en este equipo**. Se guardan las rutas locales, no los archivos. Prepara las capas antes del directo y cambia de escena durante la emisión.

## Mezclador de audio

En **Estudio → Audio**, activa el escritorio y selecciona el micrófono que quieras usar. En una fuente de vídeo puedes marcar **Incluir audio del vídeo**. Solo una pista de vídeo por escena puede aportar audio. Si cambias de escena se detiene la pista anterior y la nueva comienza desde el principio. Un vídeo con audio utiliza un proceso adicional de FFmpeg durante su reproducción. No hay retorno por los altavoces.

En **Estudio** y durante el ensayo, la grabación o la emisión, ajusta cada canal del 0 al 200 %, siléncialo o pulsa **100 %** para recuperar el nivel original. **Filtro de voz** atenúa frecuencias graves y comprime picos del micrófono. Los medidores individuales y el de salida se activan al iniciar la sesión. Si la mezcla llega a rojo, baja los niveles para evitar distorsión.

Los canales se combinan en estéreo a 48 kHz. El volumen y el silencio se mantienen al cambiar de escena durante la sesión. Los cambios afectan a todos los destinos y a la grabación. La selección de imagen y la de sonido son independientes.

### Audio por aplicación

En **Estudio → Audio → Añadir audio de aplicación**, elige hasta tres ventanas visibles antes de iniciar la sesión. El mezclador crea un canal independiente por proceso con volumen, medidor y silencio. WASAPI incluye los procesos hijos, por lo que un navegador puede mezclar varias pestañas. Comprueba el resultado en **Ensayar**.

Al elegir la primera aplicación se desactiva el escritorio para evitar audio duplicado. Si una aplicación termina, su canal queda en silencio. Vuelve a seleccionarla antes de la próxima sesión. Para recuperar la mezcla general, quita todas las aplicaciones y activa manualmente **Audio del escritorio**. Se requiere compatibilidad de Windows con captura WASAPI por proceso. Si el sistema rechaza la captura, se cancela el inicio de la sesión.

## Nitidez de la imagen

La vista previa se adapta al espacio del panel y a la escala de Windows. Para inspeccionar la imagen sin una reducción previa, activa **Vista previa a resolución completa** en **Estudio**. Con un lienzo horizontal a 1080p recibirás 1920 × 1080 píxeles en el panel. La interfaz ajusta la imagen al área visible. Esta opción requiere más memoria y procesamiento. Durante la sesión se mantienen las dimensiones establecidas al arrancar.

El MP4 se graba con calidad constante (CRF 18 en x264 o QP 18 en NVENC). Su tamaño depende del contenido. El directo conserva el límite de bitrate de la configuración de salida. Si capturas una ventana pequeña o una cámara de baja resolución, aumentar la salida no recupera el detalle original.

## Ajustar la cámara y ensayar

Selecciona una webcam o **Cámara de prueba** en la pestaña **Estudio**. Pulsa **Editar cámara**, arrastra el interior del marco para moverlo o una de las cuatro esquinas para redimensionarlo. El marco se alinea con los bordes y el centro. Mantén Mayús al arrastrar para desactivar el ajuste. Usa las flechas para moverlo con precisión o Mayús y las flechas para dar pasos más grandes. **Listo** oculta el marco. El vídeo de la cámara se recorta al centro en formato 16:9. Ajusta la posición antes de iniciar una sesión. Se conserva hasta cerrar el programa.

**Ensayar** captura y codifica el vídeo y el audio con los ajustes actuales. La salida se descarta en el equipo. No hace falta una clave, no se guarda un archivo y no se prueba la conexión a la plataforma. Pulsa **Detener** para volver a editar. Para abrir directamente el editor con el patrón de prueba, ejecuta `.\Studio\RustStudio.exe --ensayo`.

## Grabar mientras emites

En **Estudio → Grabación del directo** o en **Revisar directo**, activa **Guardar una copia MP4 del directo** antes de iniciar la sesión. Con doble lienzo, elige el formato horizontal o vertical de la copia. LiveBypass reutiliza los paquetes de vídeo y audio ya codificados. El archivo conserva la calidad del directo, los cambios de escena y los mensajes destacados. La opción empieza desactivada al abrir la aplicación. **Ensayar** sigue sin guardar archivos.

Las copias se llaman `Directo-*.mp4` y las grabaciones independientes `Grabacion-*.mp4`. Ambas se guardan junto a RustStudio.exe. El panel muestra el tamaño del archivo, el espacio disponible y, para una copia del directo, el tiempo aproximado que cabe en el disco. Por debajo de 2 GiB se muestra una advertencia. Si el disco se retrasa, pueden faltar fotogramas en la copia. Comprueba el estado de envío por separado, ya que la grabación puede continuar aunque fallen los destinos.

Los MP4 se escriben por fragmentos al llegar fotogramas clave, normalmente cada dos segundos. Tras un cierre inesperado pueden reproducirse los fragmentos completos que llegaron al disco. Es posible perder el último fragmento o una grabación muy breve. Usa **Detener** siempre que sea posible.

Durante una sesión, **Ocultar vídeo** libera la textura y evita convertir los fotogramas de vista previa en imágenes de la interfaz. FFmpeg continúa generando vídeo y el programa sigue leyendo la salida para evitar bloqueos. **Mostrar vídeo** recupera la vista previa sin reiniciar la sesión.

## Multistream

Marca las plataformas de destino y selecciona cada pestaña de **Configurar** para completar sus datos. Las casillas determinan dónde se emite. Las pestañas solo cambian el formulario. Las claves se mantienen en memoria durante la sesión y se borran al cerrar la aplicación.

Todos los destinos comparten el audio y, por defecto, la imagen. A 720p y 30 FPS, cuatro destinos necesitan unos 12,5 Mbps de subida más el tráfico de red. Verifica la recepción en cada plataforma.

### Estabilidad del directo

La webcam física se captura en un proceso FFmpeg independiente. La aplicación conserva la última imagen disponible y la reutiliza al componer el vídeo. Una webcam de 10 o 30 FPS puede así convivir con un escritorio a 60 FPS. En **Estudio** y en **Rendimiento** puedes ver la frecuencia real de la cámara. No se interpolan imágenes. El proceso adicional consume algo de memoria y se cierra al liberar la cámara.

En **Rendimiento**, compara los FPS de **Escena** con los de **Codificación** y el valor junto a cada destino. Escena cuenta los fotogramas que entrega el compositor al mezclador, aunque la imagen sea estática. El codificador puede repetir un fotograma para mantener el ritmo si se retrasa la captura. El contador de cada destino mide la salida local de FFmpeg. Comprueba también la recepción en la plataforma.

Si la escena pierde fluidez, prueba con un solo lienzo y sin efectos de cámara. Si baja la codificación, prueba NVENC en una GPU compatible. Si solo baja un destino, revisa los reintentos y el ancho de banda de subida. Para minimizar el retraso, la captura de ventanas y el mezclador conservan como máximo dos fotogramas pendientes por etapa. A partir de 48 FPS, x264 usa un ajuste más rápido en directo y ensayo, con posible pérdida de detalle en escenas de mucho movimiento.

- Durante la emisión, pulsa **Pausar** y **Confirmar pausa** para desconectar un destino. Puedes configurar y **Activar** otro sin reiniciar la sesión. Para usar los dos formatos hay que iniciar el directo con doble lienzo. Si pausas todos los destinos, la sesión local continúa hasta pulsar **Detener**. La plataforma puede dar por finalizado un directo al desconectar.
- Cada destino tiene una cola limitada y un proceso FFmpeg independiente que normalmente copia el vídeo y el audio ya codificados. Esto añade consumo de memoria por destino. Si falla una conexión, los reintentos esperan 1, 2, 4, 8 y después 10 segundos entre intentos. Una clave incorrecta requiere pausar y corregir la configuración.
- **Bitrate adaptativo** está activo por defecto en la revisión previa. Si se llena la cola o el envío deja de avanzar durante cuatro segundos después de conectar, el objetivo de vídeo baja un 30 % hasta un mínimo de un tercio del original. Tras 90 segundos estables intenta subir un 20 % del valor inicial. Cada ajuste reconecta brevemente ese destino. Mientras esté reducido se recodifica con x264 y aumenta el uso de CPU.
- El monitor suma la CPU y memoria residente de la aplicación y sus procesos FFmpeg, incluidas páginas compartidas. Los FPS, descartes del codificador, pérdidas de cola y tasas de salida describen el envío local. Pasa el cursor por el estado de un destino para ver reintentos y descartes.
- Si se pierde la cámara, el programa intenta continuar con la escena sin cámara y busca el dispositivo por nombre. Durante un directo, el cartel de emergencia se genera en memoria aunque el proceso de captura termine. Esto requiere un proceso de composición adicional en directos de una sola fuente. El mezclador intenta recuperar el micrófono seleccionado por nombre y sigue la salida predeterminada del escritorio. Puede haber silencio en el canal afectado hasta que vuelva a estar disponible.

## Dos lienzos y una captura

1. En **Fuente**, selecciona el escritorio o una ventana visible de Windows. Al cambiar de fuente se abre la vista previa. Para ventanas se usa Windows Graphics Capture mediante el filtro gfxcapture de FFmpeg. Si no llega imagen, prueba **Captura compatible (GDI)**. Las ventanas protegidas pueden bloquear la captura. Comprueba la vista previa y evita minimizar la fuente. El audio del escritorio incluye todas las aplicaciones.
2. Para emitir con dos formatos simultáneos activa **Doble lienzo**. Pulsa el botón de cada destino para alternar entre horizontal (16:9) y vertical (9:16). TikTok empieza en vertical. Asigna al menos un destino a cada formato.
3. Alterna entre **Horizontal** y **Vertical** para colocar la cámara por separado. El recorte central solo afecta al formato vertical.
4. Pulsa **Ensayar** para comprobar ambos encuadres juntos. **Grabar** guarda únicamente el lienzo seleccionado. El ensayo no envía vídeo a la red.
5. Comprueba los FPS de codificación y la estimación de subida. El segundo formato necesita otro codificador. Si los FPS bajan, prueba 720p a 30 FPS o un único formato.

## Vincular cuentas

Abre **Chat → Cuentas y conexiones** o inicia Rust Studio con `--cuentas`. No hace falta abrir puertos en el router. Cada cuenta funciona por separado y puedes combinar las conexiones directas con Social Stream Ninja.

- **Twitch**. Para leer el chat público, escribe un nombre de canal y pulsa **Leer chat**. Para acceder a tu propia cuenta y obtener la clave de emisión, pulsa **Vincular mi Twitch** y acepta el código en el navegador.
- **YouTube**. Pulsa **Continuar con Google** y autoriza el acceso de lectura. LiveBypass consulta los destinos existentes de tu canal y espera un directo activo con chat. Si existen varios directos activos, muestra el primer chat disponible. Puedes actualizar la búsqueda con **Buscar directos**.
- **Kick**. Pulsa **Vincular mi Kick** para consultar el canal y su estado. La [API de eventos](https://github.com/KickEngineering/KickDevDocs/blob/main/events/introduction.md) requiere un webhook público para recibir mensajes. El chat de Kick y el de TikTok se reciben con Social Stream Ninja. Introduce las claves de ambas plataformas en **Destinos**.

Antes de emitir, pulsa **Usar destino** en Twitch o YouTube para aplicar el servidor oficial y la clave elegida. Esto reemplaza los datos manuales de esa plataforma. Revisa los destinos marcados antes de confirmar el directo. Al desconectar una cuenta se elimina su clave vinculada para las sesiones siguientes. Una emisión en curso continúa hasta pulsar **Detener**.

### Configuración de aplicaciones

Esta compilación no distribuye credenciales OAuth. El chat público de Twitch funciona sin registrar una aplicación. Para vincular cuentas, abre **Configuración de aplicaciones** y configura solo los servicios que te interesen.

1. [Twitch](https://dev.twitch.tv/console/apps). Registra una aplicación pública e introduce su ID. Se usa el flujo de dispositivo con los permisos `chat:read` y `channel:read:stream_key`.
2. [Google Cloud](https://console.cloud.google.com/apis/credentials). Habilita YouTube Data API v3, configura el consentimiento y crea un cliente OAuth de escritorio. Si la aplicación está en pruebas, añade tu cuenta de prueba. Arrastra el JSON descargado al panel abierto. El navegador vuelve al equipo mediante un puerto asignado por Windows.
3. [Kick](https://kick.com/settings/developer). Registra una aplicación personal y usa **Copiar redirección** para pegar la URL exacta en el portal. Introduce el ID y el secreto en el panel. La redirección usa `http://localhost:38947/kick` automáticamente. Se solicita `channel:read`.

Como alternativa, se admiten las variables de entorno `LIVEBYPASS_TWITCH_ID`, `LIVEBYPASS_GOOGLE_ID`, `LIVEBYPASS_GOOGLE_SECRET`, `LIVEBYPASS_KICK_ID` y `LIVEBYPASS_KICK_SECRET`. Los datos introducidos en el panel y los tokens permanecen en memoria. Guarda las credenciales fuera del repositorio. No compartas los secretos ni los archivos JSON.

## Chat unificado

Durante un ensayo, una grabación o un directo, pulsa **Destacar** junto a un mensaje para mostrar plataforma, autor y hasta cuatro líneas de texto sobre el vídeo. El mensaje aparece en ambos lienzos y se mantiene al cambiar de escena. Pulsa **Quitar de pantalla** para ocultarlo o destaca otro para sustituirlo. También se retira al limpiar o desconectar el chat. El texto destacado pasa por un archivo temporal local que se elimina al cerrar la sesión normalmente.

Para probar el panel sin cuentas, abre **Chat** y pulsa **Probar mensajes**. El ensayo también muestra mensajes simulados si no hay un conector activo.

Para añadir otros chats, usa [Social Stream Ninja](https://socialstream.ninja/docs/local-websocket-server-guide). Cuando la lectura directa de Twitch o YouTube está activa, el panel descarta los mensajes que llegan a través de SSN para esa plataforma.

1. Configura en SSApp las fuentes de chat de tus cuentas y comprueba que llegan mensajes en Social Stream Ninja.
2. Activa **Enable Dock to use and publish via API server**, **Send chat messages to API server** y **Enable Local Server**.
3. En **Chat**, pega el ID de sesión de SSN y pulsa **Conectar SSN**. La opción local usa 3003 automáticamente. Solo abre **Opciones avanzadas de conexión** si cambiaste el puerto o usas el servidor externo.
4. Pulsa **Desconectar SSN** para cerrar ese conector y mantener las cuentas directas.

## Primera transmisión

1. Abre Rust Studio y marca las plataformas en **Destinos**. YouTube y Twitch tienen un servidor preconfigurado. Para TikTok y Kick, pega la URL de emisión que proporciona tu cuenta.
2. Elige resolución, orientación y FPS. Puedes empezar con 720p a 30 FPS. Selecciona CPU si tu equipo no admite NVENC.
3. Elige audio del escritorio o de aplicaciones y activa el micrófono si lo necesitas. Revisa los medidores en el ensayo.
4. Si quieres aparecer en pantalla, selecciona una cámara en la pestaña **Estudio**. Pulsa **Activar vista previa** para comprobar el encuadre.
5. Usa **Grabar** y después **Detener**. El MP4 se guarda junto al ejecutable. Puedes hacer esta prueba sin clave.
6. Introduce las claves que falten o usa los destinos vinculados. Pulsa **Revisar directo**, revisa los avisos, elige **Confirmar e iniciar directo** y comprueba la recepción en el panel de la plataforma. Pulsa **Detener** para finalizar.

La captura usa el escritorio completo de forma predeterminada. Cierra ventanas privadas y desactiva las notificaciones antes de emitir. La clave se oculta en la interfaz y se pasa a FFmpeg como argumento del proceso. Evita compartir la línea de comandos mientras transmites.

## Pruebas

Después de compilar, ejecuta en PowerShell desde la raíz del proyecto:

```powershell
$env:Path = "$PWD\vendor\mingw64\bin;$env:Path"
cargo +stable-x86_64-pc-windows-gnu test --release --locked
```

Ejecuta `pwsh -File .\test-window.ps1` para comprobar la captura sobre dos ventanas de color temporales y un ensayo local.

Para incluir las pruebas de captura, grabación y envío a cuatro receptores RTMP locales, añade `-- --include-ignored --test-threads=1` al comando de Cargo. Estas pruebas usan el escritorio, una salida de audio WASAPI, captura por proceso, registro temporal de un atajo de Windows, NVENC y los puertos locales 19485 a 19488 y puertos locales dinámicos. La cámara y el micrófono se simulan. Para omitir el chat externo y las ventanas de prueba, añade `--skip public_chat --skip source::window_switch` después de `--`. La prueba de chat público se conecta a Twitch en modo lectura. No se transmite a cuentas externas.

Para probar solo la copia simultánea y la recuperación de una grabación interrumpida, añade `recording:: -- --include-ignored`. Estas pruebas utilizan vídeo sintético, FFmpeg y receptores locales.

## Integración continua

Trabaja en la rama `updates`. Al subir cambios, [GitHub Actions](https://github.com/xltsignosis/livebypass/actions/workflows/updates.yml) comprueba en Windows el formato, las pruebas automáticas y la compilación de cada commit nuevo del envío. Las pruebas que necesitan captura o hardware se ejecutan localmente según la sección anterior.

Si todas las comprobaciones pasan y la revisión sigue siendo la punta de `updates`, el flujo actualiza `main` mediante avance rápido. Si las ramas divergen, integra primero los cambios de `main` en `updates`. Las solicitudes de cambios hacia cualquiera de las dos ramas solo ejecutan las verificaciones.
