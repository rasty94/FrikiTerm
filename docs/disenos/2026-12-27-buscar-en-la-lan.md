# Buscar equipos en la red local

Estado: aprobado y hecho el 27/12/2026 (v0.1.8, sin publicar).

## Qué resuelve

Dar de alta un host sin saberse su IP: en el formulario, «Buscar en la red» recorre la red, y al elegir un equipo se rellenan dirección, puerto, protocolo, nombre (si estaba vacío) y MAC (si el sistema la conoce). Usuario y contraseña los pone el usuario.

## Opciones

| Opción | A favor | En contra |
|---|---|---|
| **Probar puertos (elegida)** | Encuentra cualquier equipo con SSH o RDP en los puertos indicados | Recorre la red: un detector de intrusos puede avisar |
| Bonjour/mDNS | Discreto y con nombres | Solo ve los equipos que se anuncian |
| Las dos | Más nombres | Más código para ganar poco |

## Decisiones

- **Red y puertos editables** (pedido por Antonio). La red se propone sola, a partir de las del equipo y sin túneles; se puede escribir otra, como una VLAN o un tramo de NetBird. Los puertos se recuerdan; la red no, porque cambia con el sitio.
- **Solo redes privadas** (RFC 1918 y 100.64.0.0/10), hasta /22 y 10 puertos. Lo valida el backend.
- **Nada automático**: empieza al pulsar «Buscar» y se puede parar. Cerrar la ventana también la para.
- **No se identifica en ningún equipo.** En SSH solo lee el saludo del servidor, y un puerto que no se presenta como SSH se descarta. En RDP basta con que el puerto esté abierto.
- 64 conexiones a la vez, 0,7 s para conectar y 3 s para el saludo.
- El nombre sale del DNS inverso; la MAC, de la tabla ARP del sistema (solo equipos de la misma red).
- No está en Android.

## Límites

No ve equipos apagados, con cortafuegos o con SSH en un puerto que no se haya indicado. No hay IPv6.
