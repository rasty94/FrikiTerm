# Cliente FTP en la aplicación

Estado: hecho el 28/12/2026 en la rama `ftp-escritorio`, sin publicar.

## Qué resuelve

Conectar a «cualquier equipo que pueda necesitar FTP» (Antonio): NAS, impresoras, cámaras, alojamientos web y equipos viejos. Un host FTP se guarda como los demás y al conectar se abre el panel doble de ficheros, el mismo de SFTP: cola, velocidad, recarga y arrastrar.

## Opciones

| Opción | A favor | En contra |
|---|---|---|
| **Un protocolo más, con el panel de SFTP (elegida)** | Una sola pantalla de ficheros y el motor que ya usaba la CLI | La vista deja de llamarse «SFTP» |
| Vista aparte para FTP | No toca lo que hay | Duplica cola y panel |

## Decisiones

- **FTPS por defecto** (`AUTH TLS`), implícito (puerto 990) o sin cifrar. En claro se elige a mano, con aviso. Si el servidor no admite TLS no se sigue en claro.
- **Certificado sin autoridad conocida**: se enseña su huella la primera vez y se recuerda en `known_ftp_hosts`. La contraseña no sale hasta tenerlo aceptado. Uno que cambia avisa y vale solo esa vez.
- **Sin usuario, acceso anónimo.** La contraseña va al llavero.
- **Modo pasivo**, con el activo como opción del host. En pasivo se conecta a la IP del servidor, no a la que él diga.
- **TLS 1.2 primero y 1.3 si no lo admite.** vsftpd y ProFTPD exigen que cada canal de datos reanude la sesión TLS. En 1.3 rustls gasta un billete por canal y ProFTPD entrega dos por conexión: la subida de prueba tardaba 9 s con reintentos; en 1.2, 0,2 s.
- **Las conexiones de transferencia se reutilizan** (10 s) y se copian dos ficheros a la vez, porque muchos equipos admiten pocas conexiones. La de control se comprueba si lleva 15 s parada y se rehace sola.
- Si el servidor no tiene `MFMT` (vsftpd), el fichero se sube igual, con la fecha de la subida.

## Fuera

Conexión rápida `ftp://`, FTP en «Buscar en la red», salto por SSH o proxy, certificado de cliente y nombres de fichero que no sean UTF-8.

## Cómo se prueba

`eval "$(scripts/test-ftpd.sh up)"` levanta vsftpd (en claro, TLS e implícito), ProFTPD y Pure-FTPd en Docker. En modo activo hay que correr la prueba en la misma red que el servidor. pyftpdlib 2.2.0 (macOS, Python 3.15) se atasca en modo activo con varias subidas a la vez: deja de leer un canal con datos pendientes. No se ha encontrado la causa; los otros tres no lo hacen.
