# HDR Snip en español

Capturas de pantalla con colores correctos en monitores HDR (y también en monitores normales).
Versión modificada de [HDR Snip](https://github.com/Junior774/hdr-snip), de Junior774, con licencia MIT.

*English below.*

## Cómo empezar

Descarga `HDR-Snip.zip` desde [Releases](https://github.com/crozasc/HDR-snip/releases/latest). No hace falta instalar nada más.

1. Descomprime la carpeta en un sitio donde vaya a quedarse, por ejemplo dentro de tu carpeta de usuario.
2. Abre `hdr-snip.exe`. Aparece un icono en la bandeja, junto al reloj.
3. Pulsa **Impr Pant**, arrastra para recortar y pulsa **Enter** para copiar o **S** para guardar.

El programa no está firmado, así que Windows puede avisar la primera vez que lo abras.

## Teclas durante la captura

| Tecla | Qué hace |
|---|---|
| Enter, C o doble clic | Copia la selección |
| S | Guarda como PNG y también copia |
| F | Selecciona toda la pantalla |
| Esc o clic derecho | Cancela |

## Opciones

Haz clic derecho en el icono de la bandeja:

- **Cambiar tecla:** acepta teclas como F9 o Fin, y combinaciones como Ctrl + Shift + S.
- **Abrir carpeta de capturas** y **Cambiar carpeta:** al principio es `Imágenes\Screenshots`. Dentro se crea una carpeta por día.
- **Iniciar con Windows** y **Mostrar en el menú Inicio:** si luego mueves el programa, desactívalos y vuelve a activarlos.
- **Anclarlo:** la primera vez que lo abres se añade al menú Inicio. Búscalo ahí, haz clic derecho y elige **Anclar a Inicio**.
- **Pausar tecla:** la tecla vuelve a su función normal hasta que quites la pausa.

El idioma sigue al de Windows. Para fijarlo, cierra el programa y escribe `idioma=es` o `idioma=en` en `hdr-snip.ini`.

## Si algo falla

Junto al programa hay un archivo `hdr-snip.log` con la hora de cada captura y los errores. No contiene imágenes. La versión aparece en la primera línea del menú de la bandeja.

## Límites

- Captura solo el monitor donde está el cursor.
- En juegos y vídeos HDR, lo que brilla más que el blanco normal se ve blanco.
- Si la ventana activa se abrió como administrador, la tecla no responde. Usa el icono de la bandeja.
- Necesita Windows 10 (1903 o posterior) u 11, de 64 bits.

## Desinstalar

Desactiva **Iniciar con Windows** y **Mostrar en el menú Inicio**, pulsa **Salir** y borra la carpeta.

## Compilar

Necesitas [Rust](https://rustup.rs) en Windows y PowerShell 7:

```powershell
pwsh -ExecutionPolicy Bypass -File .\compilar.ps1
```

Para ejecutar las pruebas: `cargo test`.

## Licencia

[MIT](LICENSE). El programa original y el método de conversión HDR son de [Junior774](https://github.com/Junior774/hdr-snip).

---

# HDR Snip (English)

Screenshots with correct colours on HDR displays (standard displays work too).
Modified version of [HDR Snip](https://github.com/Junior774/hdr-snip) by Junior774, MIT licensed.

Download `HDR-Snip.zip` from [Releases](https://github.com/crozasc/HDR-snip/releases/latest).

1. Unzip the folder somewhere permanent and open `hdr-snip.exe`. An icon appears in the tray.
2. Press **Print Screen**, drag to crop, then press **Enter** to copy or **S** to save. **F** selects the full screen, **Esc** cancels.
3. Right-click the tray icon to change the key or folder, to start with Windows, or to show it in the Start menu (it is added the first time you open it, so you can pin it).

The program is not signed, so Windows may show a warning the first time. It needs 64-bit Windows 10 (1903 or later) or 11.
