# HDR Snip en español

Capturas de pantalla con colores correctos en monitores HDR (y también en monitores normales).
Versión modificada de [HDR Snip](https://github.com/Junior774/hdr-snip), de Junior774, con licencia MIT.

*English below.*

## Cómo empezar

1. Descarga `HDR-Snip-Instalador.exe` desde [Releases](https://github.com/crozasc/HDR-snip/releases/latest) y ábrelo. No pide permisos de administrador. Si ya usabas la versión portátil, conserva sus ajustes.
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
- **Iniciar con Windows** y **Mostrar en el menú Inicio:** si mueves el programa, se corrigen solos la próxima vez que lo abras.
- **Anclarlo:** la primera vez que lo abres se añade al menú Inicio. Búscalo ahí, haz clic derecho y elige **Anclar a Inicio**.
- **Pausar tecla:** la tecla vuelve a su función normal hasta que quites la pausa.

El idioma sigue al de Windows. Para fijarlo, cierra el programa y escribe `idioma=es` o `idioma=en` en `hdr-snip.ini`.

## Si algo falla

Junto al programa hay un archivo `hdr-snip.log` con la hora de cada captura y los errores. No contiene imágenes. La versión aparece en la primera línea del menú de la bandeja.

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

---

# HDR Snip (English)

Screenshots with correct colours on HDR displays (standard displays work too).
Modified version of [HDR Snip](https://github.com/Junior774/hdr-snip) by Junior774, MIT licensed.

1. Download `HDR-Snip-Instalador.exe` from [Releases](https://github.com/crozasc/HDR-snip/releases/latest) and open it (no administrator rights needed). An icon appears in the tray. To run it without installing, unzip `HDR-Snip.zip` somewhere permanent and open `hdr-snip.exe`.
2. Press **Print Screen**, drag to crop (or click a window), then press **Enter** to copy or **S** to save. **F** selects the screen under the cursor (again: all screens), **Esc** cancels. The arrow keys move the selection (**Shift**: 10 pixels, **Ctrl**: resize). With nothing selected, **Enter** copies the whole screen. With several monitors you can drag across them.
3. Right-click the tray icon to change the key or folder, to start with Windows, or to show it in the Start menu (it is added the first time you open it, so you can pin it).

The program is not signed, so Windows may show a warning the first time. It needs 64-bit Windows 10 (1903 or later) or 11.
