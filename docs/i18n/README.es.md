<h3 align="center"><a href="../../README.md">English</a> &nbsp;|&nbsp; <a href="README.zh-CN.md">简体中文</a> &nbsp;|&nbsp; <a href="README.ru.md">Русский</a> &nbsp;|&nbsp; <a href="README.tr.md">Türkçe</a> &nbsp;|&nbsp; Español</h3>

> Esta es una traducción del [README en inglés](../../README.md) tal como estaba en el commit `eb7965c` (versión 0.1.4-beta, 2026-12-30). Si el README en inglés ha cambiado desde entonces, la versión vigente es la inglesa.

<p align="center">
  <img src="../media/hero-remote.gif" alt="Ony cambia con Tab Tab de una pestaña RDP que muestra un escritorio de Windows a una pestaña VNC que muestra un escritorio de macOS, luego a una pestaña SQL donde se escribe y ejecuta una consulta, y vuelve" width="100%">
</p>

<p align="center">
  <img src="../media/rdp-windows.png" alt="Una pestaña RDP que muestra un escritorio de Windows 11 (ilustración)" width="32%">
  <img src="../media/vnc-ubuntu.png" alt="Una pestaña VNC que muestra un escritorio de Ubuntu 24.04 (ilustración)" width="32%">
  <img src="../media/vnc-macos.png" alt="Una pestaña VNC que muestra un escritorio de macOS (ilustración)" width="32%">
</p>

<p align="center"><sub>RDP a Windows, VNC a Ubuntu y a macOS. Las pantallas remotas son
capturas de Windows 11, Ubuntu 24.04 y macOS colocadas en las pestañas de Ony (créditos en
<a href="../../NOTICE">NOTICE</a>).</sub></p>

<p align="center">
  <img src="../media/hero-ssh.png" alt="Ony con sesiones SSH en pestañas y htop ejecutándose en un servidor" width="49%">
  <img src="../media/hero-sql.png" alt="Una consulta SQL y su resultado en la pestaña de base de datos de Ony" width="49%">
</p>

# Ony

**Ony es un gestor de conexiones remotas construido con la seguridad como prioridad.** Reúne en
una sola ventana sesiones SSH, SFTP, RDP y VNC, recursos compartidos SMB, bases de datos SQL y
consolas web. Todas las contraseñas se guardan en un archivo cifrado con claves derivadas mediante
Argon2id, y cada guardado se firma, de modo que si alguien modifica el archivo a tus espaldas, se
detecta.

Ony es una reescritura completa de [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT) en
Rust, centrada en la seguridad, y también en la portabilidad, la velocidad y un consumo de memoria
reducido. Dibuja con la GPU mediante [GPUI](https://www.gpui.rs) (el framework del editor Zed),
ejecuta su terminal sobre el motor de Alacritty y usa la vista web del propio sistema. No hay
Electron ni ningún navegador incluido. Además de lo que hace mRemoteNXT, Ony se conecta
directamente a **bases de datos SQL** (SQL Server, PostgreSQL, MySQL, MariaDB, Oracle y SQLite),
abre **interfaces HTTP y HTTPS** en una pestaña y tiene un **gestor de archivos de dos paneles** al
estilo de Norton Commander que copia por SFTP y **SMB** en todas las direcciones: entre servidores,
recursos compartidos de Windows y equipos NAS, y este ordenador. Lee contraseñas de **gestores de
contraseñas** (KeePass, 1Password, Bitwarden, Passbolt y Proton Pass), **escanea una red** en busca
de servidores que añadir y mantiene sincronizado el archivo de conexiones de un equipo mediante
**Git sync** (sincronización con Git).

> **No es retrocompatible con mRemoteNXT.** Ony guarda sus conexiones en su propio formato
> `.ony`, que mRemoteNG y mRemoteNXT no pueden abrir, y Ony nunca escribe un `confCons.xml`.
> Sí **importa** los archivos existentes de mRemoteNG y mRemoteNXT: abre un `confCons.xml` y Ony
> lo convierte en un `.ony` junto a él, sin tocar el original.

**[Descargar Ony](https://github.com/Sceptive/Ony/releases/latest)**: todos los instaladores están
en **Assets** en la página de la versión, con un archivo `.sha256` de sumas de comprobación para
cada sistema.

| Sistema | Archivo | Notas |
|---|---|---|
| macOS | `Ony-<version>-macos-arm64.dmg` | Apple silicon, macOS 26 o posterior. Firmado con el Developer ID de Sceptive, notarizado por Apple, y se actualiza solo. |
| Windows | `Ony-<version>-windows-x64.msi` | x64. Se actualiza solo. Aún no tiene firma de código, así que Windows pide confirmación antes de ejecutar el instalador. |
| Linux | `.AppImage`, `.flatpak`, `.deb`, `.rpm` o `.pkg.tar.zst` | x86_64, sin firmar. Las actualizaciones llegan a través del gestor de paquetes, AppImageUpdate o Flatpak. En qué distribuciones se ha probado cada uno se indica en [docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md). |

Ony sigue la apariencia del sistema, con Tokyo Night en modo oscuro o claro:

<p align="center">
  <img src="../media/light-sql.png" alt="La pestaña SQL con el tema claro" width="49%">
  <img src="../media/light-encryption.png" alt="El diálogo Change encryption con el tema claro" width="49%">
</p>

## Contenido

- [La ventana](#la-ventana)
- [Seguridad](#seguridad)
- [Gestores de contraseñas](#gestores-de-contraseñas)
- [Tab Tab: el selector de conexiones](#tab-tab-el-selector-de-conexiones)
- [Bases de datos SQL](#bases-de-datos-sql)
- [Escaneo de redes](#escaneo-de-redes)
- [SSH, SFTP y el terminal](#ssh-sftp-y-el-terminal)
- [Gestor de archivos: SFTP y SMB en dos paneles](#gestor-de-archivos-sftp-y-smb-en-dos-paneles)
- [Recursos compartidos SMB](#recursos-compartidos-smb)
- [Escritorios remotos: RDP y VNC](#escritorios-remotos-rdp-y-vnc)
- [Interfaces web: HTTP y HTTPS](#interfaces-web-http-y-https)
- [Quick Connect](#quick-connect)
- [Organizar las conexiones](#organizar-las-conexiones)
- [Espacios de trabajo en equipo](#espacios-de-trabajo-en-equipo)
- [Velocidad y memoria](#velocidad-y-memoria)
- [Plataformas](#plataformas)
- [Cómo se compara Ony](#cómo-se-compara-ony)
- [Si vienes de mRemoteNG o mRemoteNXT](#si-vienes-de-mremoteng-o-mremotenxt)
- [El archivo de conexiones](#el-archivo-de-conexiones)
- [Compilar y probar](#compilar-y-probar)
- [Licencia](#licencia)
- [Acerca de Sceptive](#acerca-de-sceptive)

## La ventana

Una ventana por archivo de conexiones: las conexiones en un árbol a la izquierda, sus pestañas a
la derecha y una barra de herramientas en la parte superior.

- **New connection** (nueva conexión), con la flecha de al lado para crear una carpeta o elegir un
  protocolo concreto.
- **Los botones del árbol:** nueva carpeta, guardar, expandir y contraer todo, ordenar y editar la
  conexión seleccionada.
- **Sync** (sincronizar), después de Save, cuando el archivo está en una copia de trabajo de Git con
  un remoto, con la flecha de al lado para elegir cada cuánto (consulta
  [Sincronización con Git](#sincronización-con-git)).
- **Las carpetas empiezan cerradas** al abrir un archivo. *Settings › Appearance › Open folders as
  the file marks them* abre en su lugar las que mRemoteNG guardó como abiertas.
- **Quick Connect** (conexión rápida), un solo campo: una dirección a la que conectarse o una red
  que escanear. Return pregunta el resto en un diálogo (consulta [Quick Connect](#quick-connect));
  la flecha lista las direcciones usadas antes, y al señalar el campo se resume lo que admite.
- **A la derecha:** el nombre y la carpeta del archivo, un shell local, Settings y el menú.

La barra de estado indica la conexión, el protocolo y la dirección de la pestaña activa, y avisa
cuando el archivo tiene cambios sin guardar o es de solo lectura.

## Seguridad

Ony trata el archivo de conexiones como lo que es: una lista de todas las máquinas a las que puedes
llegar y de sus contraseñas. Casi todo lo que sigue se configura en **Settings › Security**; cómo se
cifra y se firma el archivo se explica en [docs/ONY_FORMAT.md](../ONY_FORMAT.md), y lo que queda por
hacer, en [docs/ONY_SEC_PLAN.md](../ONY_SEC_PLAN.md).

<p align="center">
  <img src="../media/encryption.png" alt="Change encryption: AES-256-GCM o ChaCha20-Poly1305, Argon2id o PBKDF2-SHA1, solo las contraseñas o el archivo completo" width="49%">
  <img src="../media/tampered.png" alt="Un archivo modificado fuera de Ony se abre en solo lectura" width="49%">
</p>

- **Una contraseña maestra en cada archivo.** Un archivo nuevo recibe una contraseña maestra
  aleatoria de 24 caracteres, que se muestra una sola vez. La conocida contraseña integrada de
  mRemoteNG (`mR3m`) se rechaza, y un archivo importado con ella se abre en solo lectura hasta que
  le des una contraseña propia.
- **Derivación de claves con Argon2id.** La contraseña maestra se convierte en la clave del archivo
  mediante Argon2id con 64 MiB de memoria, de modo que cada intento de adivinarla en un archivo
  robado cuesta memoria además de tiempo, sobre todo en tarjetas gráficas. PBKDF2-SHA1 sigue
  disponible para los archivos que lo necesiten.
- **AES-256-GCM o ChaCha20-Poly1305.** Cada contraseña guardada se sella con un cifrado autenticado.
  *File › Change encryption…* cambia un archivo de cifrado y de derivación de claves, volviendo a
  sellar cada valor, y puede cifrar el archivo completo: también los nombres, los hosts, los nombres
  de usuario y las carpetas, no solo las contraseñas.
- **Detección de manipulaciones.** Cada guardado se firma con un HMAC-SHA256 bajo la clave del
  archivo. Si alguien sin la contraseña maestra edita el archivo, por ejemplo para que una conexión
  apunte a otra máquina, Ony lo abre en solo lectura, lo advierte y espera a que lo revises y lo
  aceptes. Quitar la firma también se detecta. Restaurar una copia anterior del archivo, firmada en
  su momento, no: una firma no puede distinguirla del original.
- **Bloqueo.** Un archivo abierto se bloquea tras un tiempo sin actividad (1, 5, 15, 30 o 60
  minutos, o nunca; 15 por defecto), cuando se bloquea la pantalla o el Mac entra en reposo, o al
  instante con *File › Lock* (⌃⌘L). Al bloquearse, se olvidan la contraseña maestra y las claves.
  Las sesiones abiertas siguen funcionando tras una pantalla de bloqueo hasta que desbloquees, y
  reconectar una pide antes la contraseña maestra.
- **Touch ID.** Si la contraseña maestra está guardada en el Llavero, Ony solo la lee después de
  Touch ID, un Apple Watch o la contraseña del Mac. Esta comprobación es de Ony: otro programa
  puede seguir pidiendo el elemento al Llavero, y entonces es el Llavero el que te pregunta.
- **Contraseñas en el portapapeles.** Una contraseña copiada se marca como oculta, de modo que los
  gestores de portapapeles la ignoran y no sale de este Mac, y se borra a los 30 segundos (de 10 a
  120, o nunca) salvo que hayas copiado otra cosa desde entonces. Las contraseñas y las claves se
  borran de la memoria una vez usadas.
- **Claves de host SSH.** La primera vez que te conectas a una máquina, Ony muestra la huella de su
  clave y pregunta antes de confiar en ella. Una clave que ha cambiado se rechaza con una
  explicación, y Ony ofrece olvidar la clave antigua y volver a conectar.
- **Certificados de bases de datos.** Cuando una conexión PostgreSQL confía en el certificado del
  servidor, Ony recuerda el primer certificado que ve y rechaza cualquier otro. Los controladores de
  SQL Server y MySQL/MariaDB no le muestran el certificado a Ony, así que en ellos "confiar" acepta
  cualquiera. El controlador de Oracle siempre comprueba el certificado y su nombre de host, por lo
  que Oracle no tiene la opción de "confiar".
- **Oculto a la captura de pantalla.** Mientras pueda haber una contraseña en pantalla (una
  contraseña maestra nueva, el editor de conexiones, una pregunta de ssh), las ventanas de Ony se
  excluyen de las capturas y de la pantalla compartida, en macOS y Windows; también puedes elegir
  que sea siempre o nunca. En macOS 15 y posteriores, las herramientas para compartir pantalla
  basadas en ScreenCaptureKit todavía pueden capturarlas.
- **El almacén de secretos del sistema.** Las contraseñas maestras y las frases de contraseña de las
  claves pueden guardarse en el Llavero, el Administrador de credenciales de Windows o Secret
  Service. En macOS está desactivado hasta que lo actives.

**Frente a servidores hostiles y archivos compartidos.** Una máquina a la que te conectas, o un
archivo de conexiones que alguien te pasa, no debería poder obtener más que la contraseña destinada
a ella:

- **SSH solo responde a las preguntas del propio ssh.** Un servidor puede hacer sus propias
  preguntas durante el inicio de sesión, con las palabras que quiera, incluidas "Enter passphrase
  for key '~/.ssh/id_ed25519'" o el aviso de contraseña de otra máquina. ssh etiqueta esas
  preguntas con la máquina que las hace, y Ony responde a la pregunta de un servidor con la
  contraseña de esa misma máquina guardada en el archivo y nada más: nunca con la frase de
  contraseña de una clave, ni con la contraseña de un host de salto o de la máquina que hay detrás.
  Con un ssh anterior a OpenSSH 8.4, que no las etiqueta, Ony se guarda las frases de contraseña
  almacenadas y solo responde con una contraseña guardada cuando no hay host de salto.
- **Las herramientas externas nunca ejecutan los valores de una conexión.** Las macros `%Host%`,
  `%Name%` y demás de una herramienta llegan a su línea de comandos como variables de entorno
  (`ONY_HOST`, `ONY_NAME`, …), escritas según las comillas que las rodean. Un host o un nombre
  preparado para escapar de las comillas, como `'; rm -rf ~ #` en `echo '%Name%'`, llega como texto
  y nunca se ejecuta, tanto si la plantilla pone sus macros entre comillas como si no.
- **VNC no expone la cuenta a un cifrado sin verificar.** TLSPlain de VeNCrypt envía el nombre de
  usuario y la contraseña dentro de un TLS que no demuestra nada sobre quién responde, así que
  cualquiera que esté en medio podría quedárselos. Ony lo rechaza salvo que la conexión pase por un
  host de salto SSH, y explica por qué. Un servidor con certificado (X509) se comprueba contra su
  propio nombre, también a través de un túnel.
- **Las contraseñas pueden quedarse en un gestor de contraseñas.** Una conexión puede leer su
  contraseña, y su nombre de usuario, de KeePass, 1Password, Bitwarden, Passbolt o Proton Pass en
  lugar del archivo, y los suelta una vez iniciada (consulta
  [Gestores de contraseñas](#gestores-de-contraseñas)).
- **Las contraseñas copiadas no salen de este Mac.** Lo que esté en el portapapeles marcado como
  contraseña, ya sea por Ony o por un gestor de contraseñas como 1Password, no se ofrece a las
  sesiones RDP y VNC. Mientras una ventana está bloqueada, a sus sesiones RDP no se les ofrece nada
  del portapapeles.

<p align="center">
  <img src="../media/hostkey.png" alt="Ony pregunta antes de confiar en la primera clave de host SSH de una máquina" width="49%">
  <img src="../media/security.png" alt="Settings, página Security" width="40%">
</p>

## Gestores de contraseñas

Una conexión puede tomar su contraseña de un gestor de contraseñas en lugar del archivo, y también
su nombre de usuario cuando no tiene uno propio. Se lee al abrir la conexión y se suelta una vez
iniciada; el archivo solo guarda qué entrada leer.

| Gestor | Cómo lo lee Ony | Qué instalar |
|---|---|---|
| <img src="https://cdn.simpleicons.org/keepassxc" alt="KeePassXC" width="40" height="40"><br>**KeePass** (`.kdbx`, tal como lo guardan KeePassXC, KeePass y Strongbox) | Abre la base de datos por sí mismo, en solo lectura; no hace falta que haya nada en ejecución | Nada |
| <img src="https://cdn.simpleicons.org/1password" alt="1Password" width="40" height="40"><br>**1Password** | A través de la herramienta de línea de comandos de 1Password, `op`; 1Password pide permitir Ony con Touch ID | `brew install 1password-cli`, y después Settings › Developer › Integrate with 1Password CLI en la app de 1Password |
| <img src="https://cdn.simpleicons.org/bitwarden" alt="Bitwarden" width="40" height="40"><br>**Bitwarden** (bitwarden.com, bitwarden.eu, tu propio servidor, Vaultwarden) | Inicia sesión con la clave de API personal de la cuenta y descifra la bóveda por sí mismo con la contraseña maestra, como hacen las apps de Bitwarden; incluye los elementos de organizaciones | Nada |
| <img src="https://cdn.simpleicons.org/passbolt" alt="Passbolt" width="40" height="40"><br>**Passbolt** (4 y 5) | Inicia sesión en tu servidor con tu clave OpenPGP (el kit de recuperación que Passbolt te hizo descargar) y descifra con su frase de contraseña, como hace la extensión de Passbolt; recursos personales y compartidos | Nada |
| <img src="https://cdn.simpleicons.org/proton" alt="Proton" width="40" height="40"><br>**Proton Pass** | A través de la herramienta de línea de comandos de Proton, pass-cli, ya que el inicio de sesión de Proton no puede hacerlo otro programa directamente | `brew install proton-pass-cli`, y después `pass-cli login` una vez |

**Cómo usar uno**

1. **Configura la cuenta, una vez por archivo** (KeePass, Bitwarden y Passbolt): *File › Password
   Managers*, y después la base de datos y su contraseña maestra, o la cuenta y cómo inicia sesión.
   El archivo los guarda sellados con su propia clave. 1Password y Proton Pass no necesitan
   configuración en Ony: inicia sesión en su herramienta, y Ony no guarda nada suyo en el archivo.
2. **Elige la entrada de una conexión:** en el editor, *Credentials › Password from*, elige el
   gestor y después *Choose…*. La lista admite búsqueda y empieza por las entradas que coinciden con
   el host o el nombre de la conexión, así que las entradas no necesitan una URL que coincida.
3. **O en Quick Connect:** en el paso de inicio de sesión, *Password from* elige una entrada del
   mismo modo, tanto para Connect como para Save and Connect.
4. **Conéctate.** La contraseña, y el nombre de usuario cuando la conexión no tiene uno, se toman de
   la entrada. Si no se puede leer el gestor, Ony explica por qué y ofrece volver a intentarlo o
   conectar sin ella.

Las referencias de 1Password se escriben como las escribe mRemoteNG, de modo que el mismo archivo
funciona en ambos. Los logotipos de arriba son marcas registradas de sus propietarios y se muestran
para identificar los gestores con los que funciona Ony ([Simple Icons](https://simpleicons.org));
Ony no está afiliado a ninguno de ellos.

## Tab Tab: el selector de conexiones

<p align="center">
  <img src="../media/switcher.gif" alt="Tab Tab, escribir para filtrar, Enter para abrir" width="85%">
</p>

Pulsa **Tab dos veces** rápidamente, en cualquier sitio, incluso dentro de un terminal o de un
escritorio remoto, y cada pestaña abierta y cada conexión del archivo aparecen como una tarjeta.

- **Escribe para filtrar.** Todas las palabras deben coincidir, en el nombre, el host, el usuario,
  el puerto, el protocolo y las carpetas. Los nombres que empiezan por lo que has escrito aparecen
  primero, y la coincidencia se resalta.
- **Enter** va a la pestaña, o abre la conexión si aún no está abierta.
- **Como Alt-Tab.** El selector se abre en la pestaña que usaste antes, así que Tab Tab Enter te
  lleva y te trae entre dos sesiones.
- **Desplazarse.** Las flechas se mueven entre las tarjetas; Tab y Shift-Tab también; Esc lo cierra.
- **Ajustes.** Puede requerir tres pulsaciones de Tab en lugar de dos, o desactivarse.

Otras teclas que funcionan dentro de las sesiones: **Ctrl-W** cierra la pestaña, incluso en un
terminal, y **Ctrl-R** reconecta una sesión que ha terminado, y ofrece reconectar un terminal que
lleva unos segundos sin responder a lo que escribes (una red caída, un servidor colgado); mientras
el terminal responde, Ctrl-R es suyo (la búsqueda en el historial de un shell). Ambas se pueden
cambiar en Settings.

## Bases de datos SQL

<p align="center">
  <img src="../media/sql-editor.gif" alt="Escribir una consulta y ejecutarla con Cmd-Enter" width="85%">
</p>

Una conexión de base de datos se abre en una pestaña propia, sin necesidad de instalar ningún otro
cliente.

- **Motores.**
  - SQL Server (tiberius).
  - PostgreSQL (tokio-postgres).
  - MySQL y MariaDB (el crate `mysql`).
  - Oracle (el controlador ligero escrito íntegramente en Rust, sin necesidad de cliente de Oracle; beta).
  - SQLite (integrado).
- **Instancias con nombre de SQL Server.** Rellena el campo *Instance* del editor (o escribe
  `server\INSTANCE` en Quick Connect), y Ony pregunta el puerto de la instancia al SQL Server
  Browser del servidor (UDP 1434). Con el puerto en 1433 o vacío se consulta al Browser; cualquier
  otro puerto se usa tal cual. A través de un host de salto, indica el puerto de la instancia, ya que
  un túnel SSH no puede transportar el UDP del Browser.
- **TLS.** Obligatorio, preferido o desactivado, con "confiar en el certificado del servidor" cuando
  no haya más remedio, y el certificado fijado como se explica arriba.
- **A través de hosts de salto.** Una conexión con host de salto llega a su servidor por un túnel
  SSH que Ony abre y cierra por ti.
- **El editor.**
  - Varias pestañas de consulta por conexión, con resaltado de sintaxis SQL y números de línea.
  - Apertura y guardado de archivos `.sql`.
  - Tus consultas se guardan con la conexión, así que estarán ahí la próxima vez.
  - Autocompletado de nombres de bases de datos, esquemas, tablas y columnas mientras escribes.
    Después de un punto, lista lo que contiene el nombre anterior: `shop.` las tablas de `shop`, y
    `o.` las columnas de la tabla a la que `FROM orders o` llama `o`.
- **Ejecución.**
  - **⌘↩** (o Shift-↩) ejecuta la selección, o la pestaña completa cuando no hay nada seleccionado;
    **Esc** la detiene.
  - Los lotes de SQL Server se dividen en cada `GO`, y los scripts de Oracle se dividen como lo hace
    SQL\*Plus.
  - Las filas van llegando a la cuadrícula a medida que se reciben. Una sentencia con varios
    resultados obtiene una pestaña de resultados para cada uno, con el tiempo que tardó y el número
    de filas.
- **Copiar y exportar.** Haz clic derecho en una fila para copiar el valor bajo el puntero, la fila o
  todas las filas con los nombres de columna, como texto separado por tabuladores que se pega en una
  hoja de cálculo en columnas. *Export to CSV…* escribe el resultado en un archivo.
- **Explorador de esquemas.** Las bases de datos, esquemas, tablas y vistas se cargan a medida que
  los abres; haz doble clic en una tabla para ver sus primeras filas.
- **Conexiones de solo lectura.** Ony lee el SQL antes de ejecutarlo y pregunta antes de cualquier
  cosa que no sea claramente una consulta. Las sesiones de PostgreSQL, MySQL, MariaDB, Oracle y
  SQLite también se abren en solo lectura en el lado del servidor.

## Escaneo de redes

<p align="center">
  <img src="../media/scan.gif" alt="Una red escrita en Quick Connect, SSH2 elegido en el diálogo, cinco servidores encontrados y añadidos a una carpeta" width="85%">
</p>

Escribe una red en lugar de un host en Quick Connect y pulsa Return. Ony pregunta qué protocolo
buscar, escanea en un diálogo con una barra de progreso, encuentra lo que responde y lo añade a tu
archivo.

- **Rangos.** Un bloque CIDR (`10.0.0.0/24`), un rango corto (`10.0.0.5-20`) o uno completo
  (`10.0.0.5-10.0.1.9`), opcionalmente con `:port`. IPv4, hasta 4.096 direcciones.
- **El puerto.** El que hayas escrito, o el puerto estándar del protocolo elegido
  (RDP 3389, SSH 22, VNC 5900, HTTP 80, HTTPS 443, SQL Server 1433, PostgreSQL 5432,
  Oracle 1521, MySQL 3306, SMB 445).
- **Discreto.** Cada dirección recibe una simple conexión TCP, que se cierra de inmediato. No se
  envía nada, no se prueba ninguna credencial y no hacen falta privilegios.
- **Resultados.**
  - Cada dirección que responde se convierte al momento en una conexión, en una carpeta nueva con
    el nombre del rango, al principio de la lista y abierta, mientras el escaneo continúa.
  - Las conexiones reciben su nombre del DNS inverso. Los servidores RDP que no lo tienen reciben el
    nombre del equipo que figura en su certificado, leído antes de cualquier inicio de sesión.
  - Stop o Escape terminan el escaneo antes de tiempo y conservan lo encontrado. El diálogo indica
    entonces cuántos respondieron y en qué carpeta están.
  - Un escaneo necesita un archivo que se pueda modificar; el diálogo lo advierte antes de empezar.
- **Velocidad.** Se prueban dieciséis direcciones a la vez con un tiempo de espera de 3 segundos,
  así que un /24 tarda segundos. Ambos valores se ajustan en **Settings › Advanced**.

## SSH, SFTP y el terminal

- **OpenSSH.** Ony ejecuta el OpenSSH del propio sistema, así que tu `~/.ssh/config`, tu agente y
  tus claves funcionan igual que en un terminal.
- **Inicio de sesión.** Por conexión: automático, un archivo de clave o el agente. Las contraseñas
  se responden desde el archivo a través del intermediario askpass de Ony, emparejadas con la
  máquina que las pide. Las frases de contraseña de las claves pueden recordarse en el almacén de
  secretos del sistema.
- **Hosts de salto.** Cualquier conexión puede encadenarse a través de otras, y las conexiones RDP,
  VNC y de bases de datos recorren la misma cadena a través de un túnel.
- **SFTP.** Un gestor de archivos de dos paneles, cada uno de los cuales puede ser este ordenador,
  cualquier conexión SSH del archivo o un recurso compartido SMB: consulta
  [Gestor de archivos: SFTP y SMB en dos paneles](#gestor-de-archivos-sftp-y-smb-en-dos-paneles).
- **El terminal.** El motor de Alacritty, con:
  - selección por palabra y por línea, copia al seleccionar, pegado entre corchetes (bracketed
    paste) y un menú contextual con Copy y Paste;
  - pestañas anidadas y paneles divididos (consulta [Pestañas y divisiones del terminal](#pestañas-y-divisiones-del-terminal));
  - informe del ratón e IME;
  - 10.000 líneas de historial de desplazamiento y zoom;
  - seis temas de color;
  - efectos de sonido mientras aparece el texto, y música de fondo generada, ambos desactivados
    hasta que los actives (consulta [Sonido del terminal](#sonido-del-terminal)).
- **Claves SSH.** Ony genera claves ed25519 (las frases de contraseña nunca llegan a una línea de
  comandos) y copia las claves públicas por ti.
- **Importar la configuración de SSH.** *File › Import SSH Configuration* convierte `~/.ssh/config`
  (con sus `Include`) en conexiones. Las claves se incluyen, y `ProxyJump` se convierte en una
  cadena de hosts de salto.

### Pestañas y divisiones del terminal

<p align="center">
  <img src="../media/terminal-split.gif" alt="Una pestaña de shell dividida a la derecha, luego hacia abajo, y después con una segunda pestaña anidada" width="85%">
</p>

Una pestaña de terminal (un shell local, una conexión SSH o una herramienta externa) puede contener
más de un terminal:

- **New Terminal Tab** añade una pestaña anidada bajo ella, en una segunda fila de pestañas. La fila
  aparece cuando hay dos, con **+** para añadir otra.
- **Split Left, Right, Up y Down** ceden la mitad del terminal que tiene el teclado a uno nuevo, en
  ese lado. Una división puede volver a dividirse, en cualquier dirección.
- **Cada terminal nuevo es una sesión propia,** que ejecuta lo mismo que la pestaña: otro shell, u
  otro inicio de sesión en la misma conexión, volviendo a leer su contraseña o su gestor de
  contraseñas. Cuando ssh pregunta algo, la pregunta indica la conexión, y el panel que pregunta
  pasa al frente. Cancel termina solo ese panel.
- **Arrastra un divisor** para cambiar el tamaño, y haz doble clic en él para volver a repartir el
  espacio a partes iguales. Haz clic en un panel, o muévete entre paneles con el teclado, para darle
  el teclado; queda resaltado con un contorno.
- **Cierre.** El atajo de Close Tab cierra primero el panel que tiene el teclado, después la pestaña
  anidada con su último panel y, por último, la pestaña de la ventana con su último terminal.
  Reconnect vuelve a iniciar solo el panel que terminó.
- **Restauración.** Las pestañas reabiertas vuelven con sus pestañas anidadas y sus divisiones. Las
  versiones anteriores a esta las reabren como un único terminal.
- Como máximo, 16 terminales por pestaña.

| | macOS | Linux y Windows |
|---|---|---|
| New Terminal Tab | ⌘T | Ctrl+Shift+T |
| Split Right | ⌘D | Ctrl+Shift+D |
| Split Down | ⇧⌘D | Ctrl+Shift+E |
| Split Left, Split Up | solo en el menú | solo en el menú |
| Ir al panel de la izquierda, la derecha, arriba o abajo | ⌥⌘ y las flechas | Ctrl+Alt y las flechas |
| Pestaña de terminal siguiente y anterior | ⌃Tab, ⌃⇧Tab | Ctrl+Alt+PageDown, Ctrl+Alt+PageUp |
| Close Pane | el atajo de Close Tab | el atajo de Close Tab |

Los comandos también están en **View** y en el menú contextual del terminal, y todos los atajos se
pueden cambiar en **Settings › General**.

<p align="center">
  <img src="../media/terminal-split.png" alt="Una pestaña de shell con dos pestañas anidadas: un registro de despliegue a la izquierda, una lista de servidores arriba a la derecha y un listado de archivos abajo a la derecha" width="85%">
</p>

### Sonido del terminal

Puedes activar una experiencia de terminal con temas de sonido. Las dos partes están desactivadas
hasta que se activan en **Settings › Terminal › Sound**, y Ony genera cada sonido mientras lo
reproduce: no hay archivos de sonido y nada pasa por la red.

<p align="center">
  <a href="../media/terminal-sound.mp4"><img src="../media/terminal-sound.png" alt="Una pestaña de shell que imprime líneas de arranque y un listado de directorio, primero solo con efectos de sonido y después con música de fondo" width="85%"></a>
</p>
<p align="center"><em>Haz clic en la imagen para ver el vídeo, con sonido. Primero, solo los efectos: las líneas de
arranque aparecen de una en una, enteras, cada una con unos tics y un pitido corto, y escribir no suena.
Después se activa la música de fondo, con el estado de ánimo Focus, bajo las mismas líneas y un
registro de compilación que inunda la pantalla y termina con la campana.</em></p>

- **Efectos de sonido.** Un tic al aparecer cada carácter, un pitido corto por cada línea nueva y un
  timbre para la campana. Tres estilos: *Chip* (ondas cuadradas, el predeterminado), *Soft* y
  *Typewriter*.
- **Lo que imprimen los programas, no lo que escribes.** Las teclas que pulsas no suenan, y tampoco
  su eco, los caracteres que el shell o el servidor devuelven mientras escribes: solo hace tic lo
  que imprime un programa, y solo sus líneas nuevas emiten el pitido. El eco que no llega en un
  segundo deja de esperarse.
- **Las avalanchas siguen siendo agradables.** Se reproducen como máximo 24 tics por segundo;
  mientras un programa imprime más que eso, como un `cat` de un archivo grande, los tics bajan a 8
  por segundo hasta que se detiene.
- **Música de fondo,** generada mientras suena, en tres estados de ánimo: *Calm*, *Focus* y *Night*.
  Se vuelve más animada mientras llega texto y se reduce a un fondo suave (pad) tras medio minuto de
  silencio. Cada pieza sale de un número, su **semilla** (seed), que se muestra en Settings: **New
  seed** elige otra y la música cambia al instante, y **Play** permite escucharla allí sin un
  terminal en pantalla. La semilla se conserva, así que la próxima vez suena la misma pieza.
- **Solo se oye el terminal que está en pantalla,** en la ventana que está al frente (Settings puede
  permitir cualquiera de las ventanas de Ony). Las pestañas en segundo plano, las ventanas
  bloqueadas y las pestañas RDP, VNC y web están en silencio, y la música se desvanece cuando se
  muestra otro tipo de pestaña.
- **Conexiones silenciosas.** Una conexión o una carpeta puede configurarse como *Silent* en el
  editor, por ejemplo una carpeta de servidores de producción. Un archivo solo puede silenciar: no
  puede activar el sonido.
- **Mute** está en el menú View, ⇧⌘M en macOS y Ctrl+Shift+Alt+M en los demás sistemas.

El sonido se reproduce por la salida predeterminada del sistema: CoreAudio, WASAPI o ALSA en Linux
(PulseAudio y PipeWire a través de sus plugins de ALSA). Mientras ambos ajustes están desactivados,
Ony no abre ningún dispositivo de audio.

## Gestor de archivos: SFTP y SMB en dos paneles

<p align="center">
  <img src="../media/sftp-copy.gif" alt="Dos servidores uno al lado del otro en el gestor de archivos; F5 copia una copia de seguridad de 180 MB de web-01 a web-02 a través de este ordenador" width="85%">
</p>

*Transfer files (SFTP)* en una conexión SSH abre un gestor de archivos al estilo de Norton
Commander: dos paneles uno al lado del otro, manejados desde el teclado, que copian de un panel al
otro. La conexión queda a la izquierda y este ordenador a la derecha, y la cabecera de cada panel
cambia lo que muestra.

- **Cualquier ubicación en cualquiera de los paneles.** Este ordenador, cualquier conexión SSH del
  archivo o un recurso compartido SMB (consulta [Recursos compartidos SMB](#recursos-compartidos-smb)),
  elegidos en la cabecera del panel (Alt-F1, Alt-F2). Así, los archivos suben, bajan, pasan entre dos carpetas de un mismo servidor
  y **de un servidor a otro**.
- **De servidor a servidor, a través de este ordenador.** Los datos se leen de un servidor y se
  escriben en el otro pasando por la memoria de este ordenador, nunca por su disco, con solo unos
  pocos megabytes retenidos a la vez. Los servidores no necesitan alcanzarse ni confiar el uno en el
  otro, pueden estar detrás de hosts de salto distintos y no reciben credenciales ni reenvío del
  agente. La línea de estado indica *through this computer* (a través de este ordenador), con la
  velocidad, para que el tiempo que tarda no sorprenda. Un movimiento dentro de un mismo servidor es
  un cambio de nombre y no mueve datos.
- **El mismo SSH que un terminal.** Ony ejecuta el `ssh` del sistema con el subsistema SFTP, así que
  las claves, el agente, los hosts de salto, los hosts conocidos de Ony, las preguntas sobre claves
  de host y las contraseñas guardadas funcionan igual que en una pestaña SSH. No hay ninguna
  biblioteca SSH aparte que configurar.

<p align="center">
  <img src="../media/sftp-conflict.png" alt="Una copia que encuentra que index.html ya existe pregunta: Replace, Skip, Keep both o Cancel all, con ambos tamaños y fechas" width="85%">
</p>

**Transferencias que no pierden datos**

- **Se escribe al lado y luego se renombra.** Un archivo se escribe como `.<name>.<number>.ony-part`
  junto a su destino y se renombra cuando está completo, así que una copia interrumpida nunca deja
  medio archivo con el nombre real.
- **Se reanuda.** Una copia interrumpida continúa desde su `.ony-part` cuando el origen no ha
  cambiado, tras comprobar que lo que hay es realmente lo que se escribió.
- **Se pregunta, no se reemplaza.** Un nombre que ya existe da lugar a una pregunta, en una franja
  bajo los paneles: Replace, Skip, Keep both o Cancel all, con ambos tamaños y fechas, y *For all
  like this* (para todos los casos como este). Mientras tanto se puede seguir navegando, y el título
  de la pestaña indica que está esperando.
- **Los movimientos conservan el original** hasta que la copia está completa y su tamaño coincide, y
  un mismo archivo al que se llega a través de dos conexiones se reconoce antes de que un movimiento
  pueda borrarlo.
- **Los fallos se recopilan.** Un archivo que falla no detiene el resto; se listan al final, con Try
  again. Las fechas y los permisos se conservan donde el destino los admite.
- **No se confía en los nombres que envía un servidor.** Un nombre que contiene `/` o que es `..` se
  rechaza, de modo que ningún servidor puede hacer que una descarga escriba fuera de su carpeta, y
  los enlaces simbólicos nunca se siguen en una copia o un borrado recursivos.

**Teclas**

| Tecla | Hace |
|---|---|
| Ctrl-Left / Ctrl-Right (Cmd en un Mac) | el panel izquierdo / derecho |
| Return, Backspace | abrir una carpeta, ir a su carpeta superior |
| Insert o Space; `+`, `-`, `*` | marcar y bajar; marcar o desmarcar por patrón, invertir |
| letras | saltar al nombre que empieza por ellas |
| F5 / F6 (Cmd-5 / Cmd-6) | copiar / mover al otro panel; F6 dentro de una misma carpeta renombra |
| Shift-F6 | renombrar |
| F7 / F8 o Delete | nueva carpeta / borrar (siempre se pregunta, con el número de elementos) |
| F9 (Cmd-9) | el menú: ordenar, archivos ocultos, ir a una carpeta, copiar la ruta, intercambiar los paneles |
| F10 | cerrar la pestaña |
| Alt-F1 / Alt-F2 | qué muestra el panel izquierdo / derecho |
| Alt-1 … Alt-4, Alt-0 | responder a la pregunta de una copia / para todos los casos como ese |
| Ctrl-R / Ctrl-U (Cmd en un Mac) | volver a leer la carpeta o reconectar / intercambiar los paneles |

Todo se puede hacer también con el ratón: la barra inferior está formada por botones, las filas
tienen un menú y las cabeceras de columna ordenan. **Arrastrar** copia, entre los paneles y desde el
Finder a un panel; soltar sobre la fila de una carpeta lo deja dentro de esa carpeta. Tab conserva
su función: Tab Tab abre aquí el [selector de conexiones](#tab-tab-el-selector-de-conexiones) igual
que en todas partes.

No se incluye: ver ni editar archivos, cambiar permisos, FTP, SCP ni mantener carpetas
sincronizadas.

## Recursos compartidos SMB

<p align="center">
  <img src="../media/smb-copy.gif" alt="El recurso compartido Projects de un NAS a la izquierda y un servidor por SFTP a la derecha; F5 copia una versión de 46 MB del recurso compartido al servidor a través de este ordenador" width="85%">
</p>

Una conexión **SMB** abre recursos compartidos de Windows, servidores Samba y equipos NAS en el mismo
[gestor de archivos](#gestor-de-archivos-sftp-y-smb-en-dos-paneles) de dos paneles, con las mismas
teclas y las mismas transferencias cuidadosas. Cualquiera de los paneles puede mostrarla, junto a
este ordenador, un servidor SSH u otro recurso compartido, de modo que una versión pasa del NAS a un
servidor con un solo F5, a través de este ordenador.

- **Recursos compartidos como carpetas.** El nivel superior de un panel SMB lista los recursos
  compartidos del servidor (sin los ocultos con `$`) y cada uno se abre como una carpeta. Una
  conexión puede empezar en un recurso compartido y en una carpeta dentro de él, configurados en el
  editor, donde **List shares…** se los pide al servidor, o escritos en Quick Connect:
  `smb://nas-01/Projects/2026` o
  `\\nas-01\Projects`.
- **Cifrado, o rechazado.** Ony habla SMB 2 y 3 y siempre firma. Por defecto **exige el cifrado de
  SMB 3** y no abre un recurso compartido que no esté cifrado, como ocurre en muchos NAS domésticos.
  *Prefer* lo abre de todos modos y lo indica en el pie del panel, *Not encrypted*; *Off* no exige
  nada.
- **Inicio de sesión.** Nombre de usuario, contraseña y dominio, desde el archivo o desde un
  [gestor de contraseñas](#gestores-de-contraseñas), como en cualquier conexión. Si al archivo le
  falta la contraseña, se pide en la pestaña. El acceso como invitado y el anónimo se rechazan, para
  que un servidor que dejaría entrar a cualquiera no se confunda con uno que te conoce.
- **Lo que SMB no demuestra.** Inicia sesión con NTLM, que no demuestra quién es el servidor:
  quienquiera que responda en esa dirección recibe una respuesta que puede atacarse sin conexión
  para obtener la contraseña. El editor lo advierte; usa SMB solo con servidores y redes de
  confianza.
- **Nombres.** Los nombres que Windows no admite, como `a:b` o `what?`, se envían con los caracteres
  de uso privado que macOS usa para ellos, y que un Mac y un servidor Samba configurado para Macs
  muestran tal como eran.
- **Sin programas auxiliares.** SMB se habla en Rust, mediante la biblioteca
  [smb2](https://crates.io/crates/smb2); no se monta nada y no hacen falta `smbclient` ni ningún
  recurso compartido del sistema.

<p align="center">
  <img src="../media/smb-panes.png" alt="El recurso compartido Projects de nas-01 en el panel izquierdo y la carpeta personal de web-01 por SFTP en el derecho" width="49%">
  <img src="../media/smb-editor.png" alt="El editor en una conexión SMB: host, puerto, recurso compartido, carpeta, List shares…, el selector Encryption en Required y la nota sobre NTLM" width="49%">
</p>

El escáner encuentra servidores SMB en el puerto 445 como cualquier otro (consulta
[Escaneo de redes](#escaneo-de-redes)). No se incluye: SMB 1, el inicio de sesión con Kerberos, los
enlaces DFS a otros servidores ni el montaje de un recurso compartido en el sistema.

## Escritorios remotos: RDP y VNC

- **RDP** funciona sobre FreeRDP 3, mediante el motor que usa mRemoteNXT.
  - **Pantalla.** El escritorio se ajusta al panel y sigue su tamaño, o es fijo o escalado, a
    resolución Retina. Cada conexión o carpeta establece, en su página *RDP display*, la
    profundidad de color y las opciones visuales de mRemoteNG (mapas de bits en caché, suavizado de
    fuentes, fondo de escritorio, temas, composición del escritorio), que cambian aspecto por ancho
    de banda. El color de 15 y 16 bits, el predeterminado de mRemoteNG, se conecta a 32 bits salvo
    que Settings indique usarlos.
  - **Redirección.** En la página *RDP local resources*: una carpeta de este Mac compartida como
    unidad, y el portapapeles, que lleva texto e imágenes en ambos sentidos (salvo las contraseñas
    copiadas) y puede desactivarse por conexión. El sonido se reproduce aquí, se queda en el equipo
    remoto (que mantiene su propio dispositivo de salida) o no se envía en absoluto, según la
    conexión.
  - **Red.** RD Gateway y reconexión automática.
  - **Certificados.** Preguntar, estricto o aceptar, con las huellas recordadas.
  - **Keep remote awake.** Evita que la sesión expire por inactividad mientras no estás.
- **VNC** funciona sobre LibVNCClient.
  - **Inicios de sesión.** Contraseña VNC, Apple, UltraVNC MS-Logon II y VeNCrypt con TLS (TLSPlain
    solo a través de un host de salto SSH).
  - **Pantalla y entrada.** Escalado o 1:1, solo visualización, texto del portapapeles y
    Ctrl-Alt-Del.

## Interfaces web: HTTP y HTTPS

Las páginas de routers, los paneles de control y las consolas de dispositivos se abren en una
pestaña, en la vista web del propio sistema (WKWebView en macOS, WebView2 en Windows), con atrás,
adelante, recargar y "abrir en el navegador".

- **Inicio de sesión.** El usuario y la contraseña guardados responden a HTTP Basic, Digest y NTLM,
  y rellenan el primer formulario de inicio de sesión. Ony nunca envía el formulario por ti, y solo
  lo rellena en el propio host de la conexión.
- **Certificados autofirmados.** Decides una vez por host, por huella, y se te vuelve a preguntar si
  el certificado cambia. Lo mismo vale para el host al que se redirige una página, como cuando
  vCenter redirige una dirección a su nombre completo; las imágenes y los scripts de otros orígenes
  solo pasan las comprobaciones del sistema.
- **Cookies.** Se guardan por archivo de conexiones; las páginas de Quick Connect no guardan
  ninguna.

## Quick Connect

Una ventana sin pestañas que reabrir empieza con el teclado en Quick Connect, también después de
escribir la contraseña de su archivo. Escribe `[protocol://][user@]host[:port]` y pulsa Return; si
escribes una red, se escanea (consulta [Escaneo de redes](#escaneo-de-redes)). Al señalar el campo
se resume todo esto, con el número de pulsaciones de Tab que abre el selector de conexiones.

1. **El protocolo.** Ony pregunta qué protocolo usar, partiendo del que indica un puerto estándar
   (`:5432` es PostgreSQL), del que se usó antes para esa dirección o del último. Un esquema se
   salta la pregunta: `ssh`, `rdp`, `vnc`, `http`, `https`, `mssql`, `postgres`, `mysql` (o
   `mariadb`), `oracle` y `smb` (o `cifs`). Una ruta indica la base de datos o, en SMB, el recurso
   compartido y la carpeta; una ruta de Windows, `\\nas-01\Projects`, es SMB tal cual.
2. **Inicio de sesión.** Los campos con los que inicia sesión ese protocolo: usuario y contraseña;
   el dominio en RDP y SMB, y el recurso compartido en SMB; la base de datos en SQL Server,
   PostgreSQL, Oracle y MySQL; en SSH, cómo inicia sesión (automático, contraseña, archivo de clave o
   agente) y el archivo de clave.
   **Advanced** contiene el puerto y los ajustes que más se cambian: los colores y el portapapeles en RDP, solo visualización en VNC, TLS
   y la confianza en el certificado del servidor en las bases de datos. **Password from** toma la
   contraseña de una entrada de un [gestor de contraseñas](#gestores-de-contraseñas) en lugar de
   escribirla.
3. **Connect o Save and Connect.** Connect mantiene la conexión fuera de tu archivo. Save and
   Connect la guarda primero en la carpeta seleccionada, contraseña incluida, y la abre desde allí;
   necesita un archivo que se pueda modificar.

Se recuerdan las últimas 20 direcciones con su protocolo. Una conexión hecha con Connect todavía se
puede guardar después: *File › Save Current Tab as Connection…*, o el clic derecho en su pestaña, la
coloca en la carpeta seleccionada y abre el editor para ponerle nombre.

## Organizar las conexiones

- **Una ventana por archivo de conexiones.** Las carpetas heredan los ajustes hacia abajo en el
  árbol; las pestañas pueden agruparse en paneles.
- **Ordenación.** Arrastrar y soltar, selección múltiple, copiar, duplicar y ordenar por nombre o
  dirección.
- **Iconos y colores.** Cada conexión o carpeta recibe uno de 69 iconos de un solo color y un color
  propio, elegido en paletas, en hexadecimal o con controles deslizantes, para muchas filas a la
  vez.
- **El editor.** Los cambios llegan al momento a las pestañas abiertas; una pestaña cuya sesión se
  ve afectada ofrece reconectar.
- **Herramientas externas.** Líneas de comandos con `%Host%`, `%Username%`, `%Port%` y otras
  macros, cuyos valores llegan al comando como variables de entorno, nunca como texto del shell
  (consulta Seguridad). La contraseña pasa por el entorno, nunca por una línea de comandos.
- **Restauración.** Las ventanas y las pestañas vuelven a donde estaban, y Ony guarda
  automáticamente y mantiene copias de seguridad numeradas.
- **Idiomas.** Inglés, checo, francés, polaco, portugués (Brasil), rumano y turco.

## Espacios de trabajo en equipo

Un equipo puede compartir sus archivos de conexiones y mantenerlos sincronizados. Git sync es la
primera forma de hacerlo, sin nada nuevo que ejecutar; hay más formas de colaborar en camino.

### Sincronización con Git

Un archivo de conexiones guardado en una copia de trabajo de Git con un remoto recibe un botón
**Sync** en la barra de herramientas.

<p align="center">
  <img src="../media/git-sync-menu.png" alt="El botón Sync de la barra de herramientas y su menú: Sync now, Sync by hand, o cada 5, 15 o 30 minutos" width="49%">
  <img src="../media/git-sync-conflict.png" alt="El archivo se modificó aquí y en el remoto: Ony pregunta si conservar tu versión o tomar la suya" width="49%">
</p>

- **Cuándo.** A mano, o cada 5, 15 o 30 minutos, desde el menú junto al botón. Es una elección de
  este ordenador para ese archivo; el archivo en sí no cambia.
- **Qué hace una sincronización.** Guarda, hace commit del archivo y de nada más (los demás cambios
  de la copia de trabajo siguen siendo tuyos), hace pull y hace push. Lo que llega del remoto se
  carga al momento, y las pestañas y carpetas abiertas quedan como estaban.
- **Cuando ambos lados lo han cambiado.** Ony pregunta: conservar tu versión o tomar la suya. La otra
  versión queda en el historial de Git. Ony nunca mezcla las dos, ya que un archivo `.ony` se firma
  como un todo.
- **Inicio de sesión.** A través de tu propio `git` y su configuración: claves SSH y agente,
  credential helpers. Nada pregunta en un terminal; si una sincronización falla, se explica el motivo
  en la ventana.
- **Contraseñas.** Todos necesitan la contraseña maestra del archivo, o bien el equipo usa
  [gestores de contraseñas](#gestores-de-contraseñas) en lugar de contraseñas guardadas en el
  archivo.
- **Copias de seguridad.** Ony guarda sus copias de seguridad en `backups/` junto al archivo:
  añádelo a `.gitignore`.

## Velocidad y memoria

- **Código nativo.** Ony es Rust nativo, salvo dos motores en C, FreeRDP y LibVNCClient. Su
  interfaz la dibuja la GPU mediante GPUI.
- **Sin motor de navegador incluido.** Las pestañas web usan la vista web del sistema.
- **Fuera del hilo de la interfaz.** Los escritorios remotos solo conservan su fotograma más
  reciente, así que una red lenta nunca acumula imágenes en cola. Cada sesión de base de datos se
  ejecuta en un hilo propio y va enviando sus filas a medida que llegan.
- **Ligero.** Con cuatro sesiones SSH y una pestaña de base de datos abiertas, la versión release de
  Ony ocupa unos 70 MB de memoria física en macOS.

## Plataformas

| | macOS | Linux | Windows |
|---|---|---|---|
| Estado | Principal: DMG firmado y notarizado | Compila y funciona | Compila y funciona, probado; MSI aún sin firma de código |
| SSH, SFTP, terminal, bases de datos | ✓ | ✓ | ✓ |
| RDP | ✓ | ✓, aún sin portapapeles | ✓ |
| VNC | ✓ | Sin probar | ✓ |
| HTTP/HTTPS | ✓ WKWebView | Todavía no | ✓ WebView2 |
| Recursos compartidos SMB | ✓ | Sin probar | Sin probar |
| Espacios de trabajo en equipo: Git sync | ✓ | ✓ | ✓ |
| Touch ID, detección del bloqueo de pantalla | ✓ | — | — |
| Actualizaciones | Sparkle | Gestor de paquetes | WinSparkle |

La versión para macOS necesita macOS 26 o posterior en Apple silicon. En Linux, lo que funciona y lo
que todavía falta se indica en [docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md).

## Cómo se compara Ony

La bóveda de Ony usa Argon2id con AES-256-GCM o ChaCha20-Poly1305, con cifrado del archivo
completo y guardados firmados; abre SQL Server, PostgreSQL, MySQL, MariaDB, Oracle y SQLite; y,
frente a servidores hostiles, fija claves de host y certificados, nunca ejecuta macros como texto
del shell, protege el portapapeles y se oculta a las capturas de pantalla, y se bloquea por sí
misma.

**Seguridad**

| App | Bóveda documentada | Bases de datos | Defensa frente a servidores hostiles |
|---|---|---|---|
| **Ony** | **Sí** | **Sí:** 6 motores | **Sí** |
| Remote Desktop Manager | Sí | No | No se indica |
| Royal TS / TSX | En parte | No | No se indica |
| Termius | Sí | No | No se indica |
| mRemoteNG | No | No | No se indica |
| MobaXterm | No | No | No se indica |
| SecureCRT | No | No | No se indica |
| XPipe | Sí | No | No se indica |
| Electerm | No | No | No se indica |
| Remmina | No | No | Comprobación de claves de host SSH |
| 1Remote | No: las contraseñas solo se ofuscan | No | No se indica |
| Tabby | No | No | No se indica |
| Apache Guacamole | En el servidor | No | No se indica |
| Teleport | No guarda secretos | Sí, como plataforma de acceso | Certificados de corta duración |

**Alcance**

| App | Sistemas | Protocolos | Licencia | Soporte empresarial | Espacios de trabajo en equipo |
|---|---|---|---|---|---|
| **Ony** | Win, Mac, Linux | SSH, SFTP, SMB, RDP, VNC, SQL, HTTP | GPL-2.0-or-later | **Sí** (Sceptive) | **Sí:** Git sync, a través de tu propio Git |
| Remote Desktop Manager | Win, Mac, Linux, móvil | RDP, SSH, VNC, HTTP, SFTP, K8s | Cerrada | Sí (Devolutions) | De pago: Devolutions Server, Hub o SQL Server |
| Royal TS / TSX | Win, Mac, móvil | RDP, SSH, Telnet, VNC, HTTP, SFTP | Cerrada | Sí (Royal Apps) | Un archivo compartido, fusionado; o Royal Server |
| Termius | Win, Mac, Linux, móvil | SSH, SFTP, Telnet | Cerrada | Sí (Termius Corporation) | De pago: bóvedas de equipo en la nube de Termius |
| mRemoteNG | Win | RDP, VNC, SSH, Telnet, HTTP | GPL-2.0 | No (comunidad) | Una base de datos SQL compartida, en beta |
| MobaXterm | Win | SSH, SFTP, Telnet, RDP, VNC | Cerrada | Sí (Mobatek) | Un archivo de sesiones compartido |
| SecureCRT | Win, Mac, Linux | SSH, Telnet, SFTP, RDP | Cerrada | Sí (VanDyke Software) | No integrado: una carpeta de configuración compartida |
| XPipe | Win, Mac, Linux | SSH, RDP, VNC, K8s | Open core, Apache-2.0 | Sí (XPipe UG) | De pago: bóvedas de equipo en tu propio Git |
| Electerm | Win, Mac, Linux, móvil, web | SSH, SFTP, Telnet, RDP, VNC, HTTP | MIT | No (comunidad) | No: sincronización para una sola persona |
| Remmina | Linux | RDP, VNC, SSH, SFTP, HTTP | GPL-2.0-or-later | No (comunidad) | No |
| 1Remote | Win | RDP, SSH, VNC, Telnet, SFTP | GPL-3.0 | No (comunidad) | Una base de datos MySQL o PostgreSQL compartida |
| Tabby | Win, Mac, Linux, web | SSH, SFTP, Telnet | MIT | No (comunidad) | No: sincronización para una sola persona |
| Apache Guacamole | Web (autoalojado) | RDP, VNC, SSH, Telnet, K8s, SFTP | Apache-2.0 | No (comunidad) | En el servidor, por usuario y grupo |
| Teleport | Win, Mac, Linux, web | SSH, RDP, K8s, SQL, HTTP | Código fuente AGPL-3.0, binarios comerciales | Sí (Gravitational) | Sí: los roles conceden el acceso |

La fila de cada competidor procede de su propio sitio web, documentación, página de precios o
repositorio, consultados el 18 de diciembre de 2026, y su columna *Espacios de trabajo en equipo*,
el 29 de diciembre de 2026. *No se indica* significa que esas páginas no dicen nada al respecto, no
que la app carezca de esa defensa. *Soporte empresarial* significa que una empresa desarrolla y
vende la app. *Espacios de trabajo en equipo* significa varias personas compartiendo un mismo
conjunto de conexiones; *De pago* significa que solo lo incluye un plan de pago. Donde Ony se queda
atrás: no hay app para móvil, ni bóveda de equipo con acceso por roles, ni Telnet ni conexión
serie.

## Si vienes de mRemoteNG o mRemoteNXT

Ony no es retrocompatible con ellos, pero se trae tus conexiones:

- **Abre tu `confCons.xml` en Ony.** Se leen los archivos de mRemoteNG y mRemoteNXT de los esquemas
  2.5 a 2.9, incluidas sus contraseñas cifradas (AES-GCM, y el AES-CBC de la 1.75 y anteriores).
- **Se crea un `.ony` junto a él.** Ony convierte el archivo en `<name>.ony` y trabaja en ese a
  partir de entonces. En el `confCons.xml` nunca se escribe, así que mRemoteNG puede seguir
  usándolo.
- **Contraseñas integradas.** Un archivo protegido solo por la contraseña integrada de mRemoteNG se
  abre en solo lectura hasta que le des una contraseña maestra propia.
- **Cifrado.** Los archivos importados conservan la derivación de claves PBKDF2 de mRemoteNG hasta
  que elijas Argon2id en *File › Change encryption…*.

## El archivo de conexiones

Un `.ony` contiene el mismo árbol que un `confCons.xml`, escrito en YAML, de modo que se puede
leer, editar a mano y revisar en un diff. Las contraseñas que contiene siguen cifradas, y la última
línea es su firma. El formato se especifica en [docs/ONY_FORMAT.md](../ONY_FORMAT.md).

Si se inicia sin una ruta, Ony abre `connections.ony` en su carpeta de configuración. Si no lo
encuentra, abre un `confCons.xml` de esa carpeta y, si tampoco lo hay, crea un `connections.ony`
vacío con una nueva contraseña maestra aleatoria:

| Sistema operativo | Carpeta |
|---|---|
| macOS | `~/Library/Application Support/Ony` |
| Windows | `%APPDATA%\Ony` |
| Linux y otros | `$XDG_CONFIG_HOME/ony`, o `~/.config/ony` |

La carpeta es privada para ti (0700), y también el archivo (0600). `ONY_PASSWORD` proporciona la
contraseña maestra sin preguntar. `ONY_TEST_PROFILE=<folder>` traslada todo, secretos incluidos, a
esa carpeta, para las pruebas.

## Compilar y probar

Las compilaciones se hacen en la máquina a la que van destinadas, con `scripts/build.sh` (macOS,
Linux, o Windows con Git Bash/MSYS2). Compila para el sistema anfitrión y deja los binarios y un
archivo `BUILDINFO` en `dist/<target>/`:

```bash
scripts/build.sh                 # release build
scripts/build.sh --test          # plus format check, clippy and all tests
scripts/build.sh --test-servers  # --test, with database, SFTP and VNC servers in Docker
scripts/build.sh --debug         # debug build
scripts/build.sh --package       # plus the packages for this OS, in dist/
scripts/build.sh --help          # all options
```

En Windows, `scripts\build.ps1` ejecuta el mismo `build.sh` desde PowerShell o cmd, con las mismas
opciones, en el bash de Git for Windows (o el de MSYS2, nunca el de WSL):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 --debug --test
```

Empaquetado:

- `scripts/package-macos.sh`: .app y DMG; firma con Developer ID, notarización, Sparkle.
- `scripts/package-windows.ps1`: MSI mediante cargo-wix; Authenticode, WinSparkle.
- `scripts/package-linux.sh`: AppImage, .deb, .rpm, paquete de Arch y Flatpak.

Leen sus ajustes de firma y de actualización del entorno; los ajustes se enumeran al principio de
cada script. Una versión para macOS se publica con `scripts/release-macos.sh`, como se describe en
[docs/MACOS_RELEASE.md](../MACOS_RELEASE.md); una para Windows, con
`scripts/release_windows.ps1`, como se describe en [docs/WINDOWS_RELEASE.md](../WINDOWS_RELEASE.md);
y una para Linux, sin firmar, con `scripts/release-linux.sh`, como se describe en
[docs/LINUX_RELEASE.md](../LINUX_RELEASE.md).

Cada script de empaquetado comprueba primero que `dist/` contiene una compilación release del código
tal como está ahora, y la genera si no es así (`scripts/ensure-build.sh`). Los iconos de la app se
generan a partir de `packaging/icon/source.jpg` con `scripts/make-icons.sh`.

Las versiones están fijadas: Rust en `rust-toolchain.toml`, y las bibliotecas en el `Cargo.toml`
raíz y en `Cargo.lock`. Los requisitos previos del sistema están en [build/deps.env](../../build/deps.env):
- **macOS:** Xcode completo con su toolchain de Metal.
- **Windows:** MSVC y WebView2 Runtime.
- **Linux:** lo que enlaza GPUI (xkbcommon, Wayland, X11/xcb, el cargador de Vulkan, fontconfig,
  freetype).

`scripts/install-deps.sh --check` informa de lo que falta, y `scripts/build.sh
--install-deps` instala los paquetes de Linux.

La prueba de fuzzing (`tests/mutation.rs`) usa una semilla fija. `ONY_FUZZ_SEED=random` prueba una
nueva y `ONY_FUZZ_ROUNDS` establece el número de entradas; un fallo imprime la semilla y la entrada.

El plan de desarrollo está en [docs/ONY_DEVPLAN.md](../ONY_DEVPLAN.md).

## Licencia

GPL-2.0-or-later; consulta [LICENSE](../../LICENSE) y [NOTICE](../../NOTICE).

La interfaz y el terminal usan IBM Plex Mono, integrada y bajo la SIL Open Font License 1.1:
consulta [crates/ony-app/fonts](../../crates/ony-app/fonts/README.md). El tema es Tokyo Night,
oscuro o claro según el sistema, con los colores del Tokyo Night de enkia (MIT).

## Acerca de Sceptive

<a href="https://www.sceptive.com/">
  <img src="../sceptive/logo-on-white.png" alt="Sceptive" height="61">
</a>

Ony está desarrollado por [**Sceptive LLC**](https://www.sceptive.com/). Sceptive ayuda a
organizaciones y empresas a reforzar su ciberresiliencia con una red global de ciberdefensa,
criptografía poscuántica y experiencia real en seguridad.

| | |
|---|---|
| Correo electrónico | [support@sceptive.com](mailto:support@sceptive.com) |
| LinkedIn | [linkedin.com/company/sceptive](https://www.linkedin.com/company/sceptive/) |
| Web | [sceptive.com](https://www.sceptive.com/) |
