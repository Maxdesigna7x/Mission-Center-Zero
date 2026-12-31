<p align="center"><img src="mission-center-zero.svg" width="96" alt=""></p>

# Mission Center Zero

Monitor de recursos para Linux y Wayland, escrito en Rust. Muestra la actividad del equipo, agrupa los procesos por aplicación y permite consultar y gestionar servicios de systemd. Conserva el diseño oscuro de [Mission Center Randy Lite](https://github.com/Maxdesigna7x/Mission-Center-Randy-Lite) con un motor de dibujo propio.

![Mission Center Zero con el uso de cada procesador lógico durante el último minuto](capturas/rendimiento.png)

## Instalar la versión compilada

Descarga el archivo para Linux x86-64 y su suma SHA-256 desde [Releases](https://github.com/Maxdesigna7x/Mission-Center-Zero/releases/latest). Abre una terminal en la carpeta de descarga y ejecuta estos comandos para la versión 0.1.0.

```bash
sha256sum -c mission-center-zero-v0.1.0-linux-x86_64.tar.gz.sha256
tar -xzf mission-center-zero-v0.1.0-linux-x86_64.tar.gz
cd mission-center-zero-v0.1.0-linux-x86_64
./install.sh
```

Busca **Mission Center Zero** en el menú de aplicaciones o ejecuta `~/.local/bin/mission-center-zero`. El instalador es por usuario. Conserva Lite y sus preferencias. También puedes ejecutar `./mission-center-zero` en la carpeta extraída.

La descarga requiere una sesión Wayland, glibc 2.39 o posterior, libgcc y una fuente compatible. Se recomienda Adwaita Sans. También se busca DejaVu Sans. Para elegir otro archivo TrueType, define `ZERO_FONT`.

## Compilar desde el código fuente

Usa Rust estable reciente, Cargo, un enlazador y las dependencias básicas de compilación de Linux. La interfaz usa el protocolo Wayland y memoria compartida. No requiere GTK ni Cairo.

```bash
git clone https://github.com/Maxdesigna7x/Mission-Center-Zero.git
cd Mission-Center-Zero
./install.sh
```

Para probar sin instalar, ejecuta `cargo build --release --workspace --locked` y después `./run`. Conserva `zero-icons` junto al ejecutable principal. Este auxiliar decodifica los iconos PNG y SVG del tema local cuando aparecen nuevas aplicaciones.

## Uso

- **Rendimiento** muestra CPU, memoria, unidades, red y GPU. El lápiz permite reordenar y ocultar dispositivos o editar su color. Elige un color con el ratón o escribe seis dígitos hexadecimales y pulsa Enter. El menú superior ajusta el intervalo de 0,25 a 5 segundos y el suavizado.
- **Aplicaciones** permite ordenar, buscar por nombre o PID, expandir grupos y alternar el mapa de calor. El clic derecho abre las acciones y el submenú de señales. El doble clic abre Propiedades. Las aplicaciones web de Chrome comparten los procesos del navegador.
- **Servicios** muestra unidades de sistema y de usuario. Las acciones de inicio, reinicio y parada dependen de los permisos de systemd.

| Atajo | Acción |
|---|---|
| Ctrl+1, Ctrl+2, Ctrl+3 | Cambiar de vista |
| Ctrl+F | Buscar |
| Espacio | Pausar o reanudar fuera del buscador |
| Esc | Volver, cerrar el panel, salir de la edición o cerrar la ventana |

Las operaciones que afectan a procesos o servicios requieren confirmación. Las señales usan descriptores de proceso de Linux y comprueban la identidad y el propietario del proceso. Forzar un cierre puede descartar cambios sin guardar.

## Recursos y compatibilidad

Eco está activo por defecto. Si Resource Sidebar está en uso, Zero puede leer su historial local reciente y aprovechar el porcentaje de GPU. Si falta, continúa con sus propios recolectores. Al entrar en GPU o Aplicaciones se activa la consulta directa. Usa `mission-center-zero --full` para consultar directamente la GPU desde el inicio.

La disponibilidad de sensores, memoria proporcional, tasas de transferencia y métricas GPU depende del hardware y los permisos. Los datos de NVIDIA por proceso requieren NVML compatible. Para ampliar las lecturas Zero utiliza herramientas locales como `ss`, `ip`, `nmcli`, `udisksctl` y `systemctl`. La ventana usa escalas enteras y un tamaño mínimo de 835 × 602. La entrada de texto admite símbolos básicos del mapa de teclado de Wayland.

## Verificación y empaquetado

```bash
cargo fmt --all --check
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo build --locked --release --workspace
./tools/package
```

`tools/package` escribe el paquete y su suma de comprobación en `dist/`. Con las dependencias de Cargo ya descargadas, `./tools/check` añade pruebas de protocolo, cambios de tamaño, ratón y teclado en una sesión privada de Mutter. Requiere Python con PyGObject, D-Bus, systemd, Mutter con monitor virtual y un dispositivo DRM con DMA-BUF. Las señales reales se prueban sobre procesos creados para el ensayo. Las pruebas de interfaz simulan la ejecución de las operaciones de servicios.

## Desinstalar

```bash
data="${XDG_DATA_HOME:-$HOME/.local/share}"
rm -f ~/.local/bin/mission-center-zero
rm -f ~/.local/lib/mission-center-zero/{mission-center-zero,zero-icons}
rmdir ~/.local/lib/mission-center-zero
rm -f "$data/applications/mission-center-zero.desktop"
rm -f "$data/icons/hicolor/scalable/apps/mission-center-zero.svg"
```

Las preferencias se conservan en `$XDG_CONFIG_HOME/mission-center-zero/settings` o `~/.config/mission-center-zero/settings`.

## Licencia

GPL-3.0 o posterior. Véase [COPYING](COPYING). Basado en Mission Center Randy Lite 0.7.0, revisión [33340d8](https://github.com/Maxdesigna7x/Mission-Center-Randy-Lite/tree/33340d82ff3dda0f13751600e6c36ddaf51ee316). Conserva el icono original y adapta los recolectores y controles de Lite.
