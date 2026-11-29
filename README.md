# ImplicitForge

A desktop SDF modeler with twelve editable scenes, a build-from-scratch workshop, layered CSG stamps, and parallel CPU/GPU sphere tracing.

Windows needs the MSVC C++ build tools, macOS the Xcode command line tools, and Linux a Wayland or X11 session with xkbcommon (`libxkbcommon-x11` on X11).

The window starts on CPU. Select GPU or launch `just run --gpu` to try hardware compute. Check the adapter name in the inspector. `WGPU_BACKEND` can restrict probing to `dx12`, `metal`, `vulkan` or `gl` on a supported platform. Adapter failures leave CPU rendering available. `--cpu` disables probing.

| Action                    | Control                                                                                                                                                                                             |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Choose scene              | Open either menu and press its matching digit: `0` always selects Empty Workshop, `1`–`9` for models.                                                                                               |
| Orbit, zoom, reset camera | Drag or arrow keys, wheel or `+` / `-`, `R`                                                                                                                                                         |
| Edit preset geometry      | Drag the slider, or click the numeric value, type a number and press Enter. Scene controls are percentages.                                                                                         |
| Add or cut geometry       | Use Stamp tool. Shapes: Sphere, Box, Torus, Cylinder, Capsule, Rounded box. Set dimensions, position, orientation and blend width. Preview, Apply and Undo.                                         |
| Use exact values          | Click a stamp value to edit in world units; press Enter to apply, Esc to cancel. Invalid/out-of-range numbers remain highlighted for correction. Numeric text uses ASCII digits and decimal points. |
| Build from scratch        | Choose Empty Workshop. In Stamp tool, start with Union or Smooth union; choose geometry and positioning before Apply. First successful additive stamp creates the model.                            |
| Compare renderers         | `G` switches compute, `B` toggles CPU pruning                                                                                                                                                       |
| Primitive costs           | Cost map or `H` toggles counts from the active renderer. GPU heatmaps use actual per-pixel GPU execution; fixed colors show work, not elapsed time. CPU pruning comparison uses `B`.                |
| Fullscreen                | `F11` to toggle, `Esc` to return                                                                                                                                                                    |
