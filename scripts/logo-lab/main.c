#include <gtk/gtk.h>
#include <webkit2/webkit2.h>
#include "page.h"

// Match src-tauri/src/linux_graphics.rs before GTK or WebKit starts any threads.
static void configure_graphics(gboolean safe_mode) {
    if (safe_mode) {
        g_setenv("WEBKIT_DISABLE_DMABUF_RENDERER", "1", TRUE);
        g_setenv("WEBKIT_DISABLE_COMPOSITING_MODE", "1", TRUE);
        return;
    }
    const char *backend = g_getenv("GDK_BACKEND");
    const char *display = g_getenv("WAYLAND_DISPLAY");
    gboolean wayland = backend
        ? (g_str_equal(backend, "wayland") || g_str_has_prefix(backend, "wayland,"))
        : (display && *display);
    if (wayland && g_file_test("/sys/module/nvidia", G_FILE_TEST_IS_DIR)
            && !g_getenv("WEBKIT_DISABLE_DMABUF_RENDERER")
            && !g_getenv("WEBKIT_DISABLE_COMPOSITING_MODE")
            && !g_getenv("WEBKIT_DMABUF_RENDERER_FORCE_SHM")) {
        g_setenv("__NV_DISABLE_EXPLICIT_SYNC", "1", FALSE);
    }
}

int main(int argc, char **argv) {
    gboolean safe_mode = argc == 2 && g_str_equal(argv[1], "--safe-mode");
    if (safe_mode) argv[--argc] = NULL;
    configure_graphics(safe_mode);
    if (!gtk_init_check(&argc, &argv)) {
        g_printerr("Нет доступа к дисплею. Откройте Iolit-Logo-Lab.html в браузере.\n");
        return 1;
    }
    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_title(GTK_WINDOW(window), "Iolit · Цвет логотипа");
    gtk_window_set_default_size(GTK_WINDOW(window), 980, 610);
    gtk_widget_set_size_request(window, 720, 510);
    gtk_window_set_position(GTK_WINDOW(window), GTK_WIN_POS_CENTER);
    GdkPixbufLoader *loader = gdk_pixbuf_loader_new_with_type("svg", NULL);
    if (loader) {
        gdk_pixbuf_loader_set_size(loader, 128, 128);
        gdk_pixbuf_loader_write(loader, crystal, sizeof crystal, NULL);
        if (gdk_pixbuf_loader_close(loader, NULL))
            gtk_window_set_icon(GTK_WINDOW(window), gdk_pixbuf_loader_get_pixbuf(loader));
        g_object_unref(loader);
    }
    WebKitWebView *view = WEBKIT_WEB_VIEW(webkit_web_view_new());
    GdkRGBA bg;
    gdk_rgba_parse(&bg, "#131315");
    webkit_web_view_set_background_color(view, &bg);
    gtk_container_add(GTK_CONTAINER(window), GTK_WIDGET(view));
    g_signal_connect(window, "destroy", G_CALLBACK(gtk_main_quit), NULL);
    webkit_web_view_load_html(view, (const char *)page, NULL);
    gtk_widget_show_all(window);
    gtk_main();
    return 0;
}
