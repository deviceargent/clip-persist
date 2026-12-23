# clip-persist

Servicio nativo en Rust para persistir el portapapeles de Windows en disco y restaurarlo automáticamente tras reiniciar la PC, sin depender de la nube de Microsoft. CLI de un solo binario, sin UI.

## Características

- **0% CPU en reposo:** usa `AddClipboardFormatListener` sobre una ventana oculta `HWND_MESSAGE` (`WM_CLIPBOARDUPDATE`), sin bucles ni *polling*.
- **Texto y archivos:** persiste texto (`CF_UNICODETEXT`) y rutas de archivos copiados desde el Explorador (`CF_HDROP`).
- **Escritura atómica:** guarda en `%LOCALAPPDATA%\clip-persist\clipboard_history.json` con tmp + `rename` para resistir cortes de luz.
- **Toggle de inicio automático sin UI:** `autostart on/off/status` escribe/lee `HKCU\...\CurrentVersion\Run` con la ruta absoluta del exe.
- **Historial de 50 items** con deduplicación de entradas consecutivas idénticas, en JSON legible por agentes.

## Uso

```bash
cargo build --release
```

### Modos de ejecución

```bash
clip-persist daemon    # escucha cambios del portapapeles (0% CPU en reposo)
clip-persist boot      # restaura el ultimo portapapeles al iniciar PC y queda escuchando
clip-persist restore   # restaura inmediatamente el ultimo item guardado
clip-persist history   # imprime el historial persistido en JSON
```

### Toggle de inicio automático

```bash
clip-persist autostart on     # registra "clip-persist boot" en HKCU Run
clip-persist autostart off    # lo quita
clip-persist autostart        # estado en JSON: {"enabled":true,"command":"..."}
```

## Arquitectura

| Módulo | Rol |
|---|---|
| `src/main.rs` | CLI, bucle de mensajes Win32, ventana de solo mensajes (`HWND_MESSAGE`), registro/desregistro del autostart en `HKCU\...\Run` |
| `src/clipboard.rs` | Lectura (`CF_HDROP` prioritario, luego `CF_UNICODETEXT`) y escritura al portapapeles del sistema, incluida la estructura `DROPFILES` |
| `src/storage.rs` | Persistencia atómica del historial JSON (tmp + rename), dedupe, truncado a 50 items |

## Notas de diseño

- El daemon no restaura al arrancar; para eso está `boot` (pensado para el registro de inicio de Windows).
- La restauración usa `SetClipboardData` con memoria `GMEM_MOVEABLE`, ownership transferida al sistema.
- Cero dependencias fuera del crate `windows` de Rust: nada de servicios, nada de nube.

## Licencia

MIT