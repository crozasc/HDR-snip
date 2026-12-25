# HDR Snip

[English](README.md) | **Español**

Capturas de pantalla con colores correctos en monitores HDR (y también en monitores normales).
Versión modificada de [HDR Snip](https://github.com/Junior774/hdr-snip), de Junior774, con licencia MIT.

## Cómo empezar

1. Descarga `HDR-Snip-Instalador.exe` desde [Releases](https://github.com/crozasc/HDR-snip/releases/latest) y ábrelo. Elige el idioma (inglés o español) y sigue los pasos. No pide permisos de administrador. Si ya usabas la versión portátil, conserva sus ajustes.
2. Aparece un icono en la bandeja, junto al reloj.
3. Pulsa **Impr Pant**, arrastra para recortar (o haz clic en una ventana) y pulsa **Enter** para copiar o **S** para guardar.

Si prefieres no instalar nada, descarga `HDR-Snip.zip`, descomprímelo en un sitio donde vaya a quedarse y abre `hdr-snip.exe`.

El programa no está firmado, así que Windows puede avisar la primera vez que lo abras.

## Teclas durante la captura

| Tecla | Qué hace |
|---|---|
| Clic en una ventana | La selecciona. Con doble clic, la copia |
| Enter, C o doble clic | Copia la selección |
| S | Guarda como PNG y también copia |
| Flechas | Mueven la selección 1 píxel; con Shift, 10 |
| Ctrl + flechas | Cambian su tamaño |
| F | Selecciona la pantalla donde está el cursor. Otra vez: todas las pantallas |
| Esc o clic derecho | Cancela |

Si no has seleccionado nada, **Enter** copia y **S** guarda la pantalla donde está el cursor. Al arrastrar aparece una lupa para acertar con el borde.

Los botones y la ayuda de la parte superior también se pueden pulsar con el ratón.

Con varios monitores se capturan todos a la vez: puedes recortar en cualquiera o arrastrar de uno a otro.

## Opciones

Haz clic derecho en el icono de la bandeja:

- **Cambiar tecla:** acepta teclas como F9 o Fin, y combinaciones como Ctrl + Shift + S.
- **Abrir carpeta de capturas** y **Cambiar carpeta:** al principio es `Imágenes\Screenshots`. Dentro se crea una carpeta por día.
- **Excluir del historial del portapapeles:** lo que copies o guardes se puede seguir pegando, pero Windows no lo deja en el historial (Win + V) ni lo envía a tus otros equipos. Viene desactivado.
- **Iniciar con Windows** y **Mostrar en el menú Inicio:** si mueves el programa, se corrigen solos la próxima vez que lo abras.
- **Anclarlo:** la primera vez que lo abres se añade al menú Inicio. Búscalo ahí, haz clic derecho y elige **Anclar a Inicio**.
- **Pausar tecla:** la tecla vuelve a su función normal hasta que quites la pausa.
- **Language / Idioma:** inglés o español. El cambio es inmediato. El programa empieza en inglés, salvo que elijas español en el instalador.

## Si algo falla

Junto al programa hay un archivo `hdr-snip.log` con la hora de cada captura y los errores. No contiene imágenes. La versión aparece en la primera línea del menú de la bandeja.

## Privacidad

- **Sin internet:** el programa no contiene código de red. No busca actualizaciones ni envía datos.
- **Teclado:** para recibir Impr Pant antes que Windows, el programa intercepta el teclado, así que Windows le pasa cada tecla que pulsas mientras está abierto. Solo comprueba si es la tecla de captura; no guarda ni envía ninguna. Ocurre lo mismo si eliges Re Pág, Av Pág, Fin, Inicio, Insertar, Suprimir, F12, una combinación con Win o una tecla que ya usa otro programa. Con otras teclas, como F9, solo lo hace mientras hay una captura abierta o estás cambiando la tecla. **Pausar tecla** también lo desactiva.
- **Portapapeles:** al copiar, y también al guardar, la imagen queda en el portapapeles. Si en Windows están activados el historial (Win + V) o la sincronización entre dispositivos, la imagen puede quedar ahí o llegar a tus otros equipos. Para evitarlo, activa **Excluir del historial del portapapeles** en el menú de la bandeja. Se aplica desde la siguiente copia; las anteriores siguen en el historial hasta que las borres. Otros gestores de portapapeles pueden no respetarlo.
- **Archivos:** además de tus capturas, solo escribe `hdr-snip.ini` (ajustes), `hdr-snip.log` y sus accesos directos. El registro no contiene teclas, títulos de ventanas ni imágenes.

## Límites

- En juegos y vídeos HDR, lo que brilla más que el blanco normal se ve blanco.
- Si la ventana activa se abrió como administrador, Impr Pant no responde (o abre el recorte de Windows). Usa el icono de la bandeja o elige otra tecla, como F9.
- Necesita Windows 10 (1903 o posterior) u 11, de 64 bits.

## Desinstalar

Hazlo desde **Configuración > Aplicaciones** de Windows. Tus capturas no se borran.

Si usas la versión portátil, desactiva **Iniciar con Windows** y **Mostrar en el menú Inicio**, pulsa **Salir** y borra la carpeta.

## Compilar

Necesitas [Rust](https://rustup.rs) en Windows y PowerShell 7:

```powershell
pwsh -ExecutionPolicy Bypass -File .\compilar.ps1
```

Para ejecutar las pruebas: `cargo test`.

Para crear el instalador y el zip, instala Inno Setup (`winget install JRSoftware.InnoSetup`) y ejecuta `empaquetar.ps1` de la misma forma. Quedan en `target\publicar`.

## Licencia

[MIT](LICENSE). El programa original y el método de conversión HDR son de [Junior774](https://github.com/Junior774/hdr-snip).
