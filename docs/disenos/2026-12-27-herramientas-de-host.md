# Herramientas de host (v0.1.8, escritorio)

Estado: aprobado y hecho el 27/12/2026, también el punto 6 (LAN), con diseño propio en `2026-12-27-buscar-en-la-lan.md`.

## Para qué

Tener a mano lo que se hace a diario con un servidor (ver si responde, cómo está, reiniciar un
servicio, mirar un registro) sin recordar cada comando ni salir de FrikiTerm.

**No entra**: gráficas o monitorización continua, acciones sobre varios hosts a la vez, servidores
Windows, instalar nada en el servidor, guardar la contraseña de `sudo`.

**Sería un fracaso si**: cambiara algo en un servidor sin que se vea el comando y el host, o si
mirar la ficha tuviera efectos en él.

## Opciones

- **A. Comandos ya hechos en Accesos rápidos.** Muy poco trabajo; la salida la lee uno mismo.
- **B. Ficha de solo lectura y acciones en una terminal a la vista.** Se ve el estado y qué se ejecuta;
  hay que adaptarlo a cada distribución.
- **C. Panel completo con botones y listas.** Lo más cómodo; mucho más trabajo y oculta lo que hace.

**Elegida por Antonio: B + A.**

## 1. Sin conectar (clic derecho sobre el host)

| Acción | Qué hace |
|---|---|
| Comprobar | Resuelve el nombre y abre un TCP al puerto. Muestra IP, tiempo o el error. Plazo: 5 s. No se identifica. |
| Encender por red | Envía el paquete mágico a la MAC del host. Solo aparece si el host tiene MAC. |
| Copiar dirección | `host` al portapapeles. |
| Copiar comando SSH | `ssh -p puerto -J salto usuario@host`, sin las partes por defecto. |
| Instalar mi clave | Elige una clave del llavero, conecta y usa `key_install`, que ya existe en Llavero. |

- `SessionConfig` gana `mac` (opcional, validada), y el formulario de host su campo.
- El paquete va por UDP 9 a `255.255.255.255` y, si el host resuelve a una IPv4 privada, también al
  `.255` de su `/24`. No hay respuesta que esperar: la app dice «enviado», no «encendido».
- Con salto o proxy, «Comprobar» sale desactivado y dice por qué: desde aquí no se llega directo.
- Comprobar, encender y copiar la dirección valen para cualquier protocolo con red; el resto, solo SSH.

## 2. Ficha del host (solo lectura)

```text
web-01 · Rocky Linux 10 · encendido hace 41 días            [Actualizar]
CPU 0,4 (4 núcleos)   Memoria 61 %   Disco / 83 %
Servicios      1 fallido: nginx.service          [Estado] [Registro] [Reiniciar]
               Buscar servicio…
Contenedores   web (en marcha)                   [Registro] [Entrar] [Reiniciar]
Puertos        22, 80, 443
Sistema        [Actualizar paquetes] [Reiniciar equipo] [Apagar equipo]
```

- Se abre con «Ficha del host» en el clic derecho. Solo hosts SSH.
- Usa su propia conexión, sin activar los túneles del host ni contar como «reciente», y la cierra al
  salir. Las preguntas de clave y contraseña son las de siempre.
- Una sola orden por `exec`, con `sh -c` (el usuario puede tener fish) y `LC_ALL=C`; secciones con
  marcas y tamaño limitado en el remoto. Plazo: 10 s. Se refresca a mano.
- Fuentes: `/proc/loadavg`, `/proc/meminfo` (`MemAvailable`), `/proc/uptime`, `df -Pk`, `systemctl`,
  `ss -tln`, `docker` o `podman`, `id -u`.
- Lo que falte se dice por sección («sin systemd», «sin permiso para Docker»); no tumba la ficha.
  En macOS y BSD se ve lo que haya.
- Sin `sudo`: Podman enseña solo los contenedores del usuario, y la ficha lo indica.

## 3. Acciones

- Abren **una pestaña nueva** y escriben ahí el comando; nunca en una terminal ya abierta, que podría
  tener un editor en marcha.
- Se escribe cuando el servidor ha enviado texto y lleva 300 ms callado. Si en 10 s no ocurre, no se
  escribe nada y se avisa, con el comando para copiarlo.
- **Las que cambian algo** (reiniciar servicio, contenedor o equipo, apagar, actualizar) piden
  confirmación antes, con el nombre del host y el comando exacto.
- Llevan `sudo` si el usuario no es root. La contraseña se teclea en la terminal.
- Nombres de servicio y contenedor: solo `[A-Za-z0-9@_.:\-]`, sin empezar por `-`, y entre comillas
  simples. Vienen del servidor, así que uno que no cumpla se muestra sin botones.
- Actualizar: `apt update && apt upgrade`, `dnf upgrade`, `apk upgrade`, `pacman -Syu` o
  `zypper update`, sin `-y`: la última palabra se da en la terminal. Otra distribución: sin botón.

## 4. Comandos ya hechos en Accesos rápidos

Botón «Añadir comandos típicos»: una lista con casillas que copia los elegidos a los accesos rápidos
del usuario, donde se editan como cualquier otro. No se añade nada solo ni se pisa uno con el mismo
nombre. Todos son de consulta: espacio en disco, carpetas que más ocupan, memoria, procesos por CPU,
puertos a la escucha, servicios fallidos, errores del registro de hoy, registro en vivo, últimos
accesos, IP y rutas, contenedores.

## Piezas

- Backend: `cmd/tools.rs` (comprobar, encender, ficha) con el análisis de la salida en funciones puras.
- Interfaz: `lib/host-tools.ts` (comandos por distribución, comillas, comando SSH), `HostInfoView.svelte`
  y el menú de `HostsView.svelte`. Textos en ES y EN.
- Sin dependencias nuevas.

## Comprobación

- Pruebas de: análisis de la ficha con salidas reales guardadas de Debian, Rocky y Alpine, secciones
  ausentes o cortadas, nombres hostiles, MAC y paquete mágico, comandos por distribución.
- Playwright con el backend simulado: menú, ficha, confirmación, comandos típicos.
- Que la orden de la ficha no cambia nada: revisión a mano, y ejecución en contenedores.
- A mano, Antonio: encender un equipo real y la ficha en un servidor suyo.

## Orden

1. SFTP en la carpeta personal (aparte de este diseño).
2. Bloque 1.
3. Bloque 4.
4. Bloque 2.
5. Bloque 3.
6. Descubrir equipos de la LAN: diseño propio. Podrá rellenar también la MAC.

Cada bloque es un commit que funciona por sí solo: la v0.1.8 se puede cerrar después de cualquiera.
