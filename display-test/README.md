# display-test

Test app for a new device with a touch display, set as `on-run` of a product without chromium.

It shows:
- a white line along the screen border and a colour in every corner (red is top left, green top right, blue bottom left, yellow bottom right), so a cropped or turned picture is visible
- colour ramps and a moving square (tearing, frame rate)
- every finger with its position, touches leave a trail
- buttons for the brightness and to turn the display off for 3 seconds
- the display size, whether there is a touchscreen, kernel, cpu temperature and ip addresses

Everything is drawn without the gpu, so it also works when only the gpu driver has a problem in the app. The compositor still needs EGL.
