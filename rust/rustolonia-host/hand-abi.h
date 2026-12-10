/* Hand-written interfaces, derived from the vtables in rustolonia-sys/src.
   Regenerate with rustolonia-host/tools/hand_abi.py when they change. */
struct IAvnAppHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnAppHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnAppHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnAppHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_started)(IAvnAppHandler* self); /* slot 3 */
};
struct IAvnResourceValueVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnResourceValue* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnResourceValue* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnResourceValue* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_kind)(IAvnResourceValue* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_boolean)(IAvnResourceValue* self, int32_t* p0); /* slot 4 */
    AvnHResult (AVN_CALL *get_integer)(IAvnResourceValue* self, int64_t* p0); /* slot 5 */
    AvnHResult (AVN_CALL *get_double)(IAvnResourceValue* self, double* p0); /* slot 6 */
    AvnHResult (AVN_CALL *get_string)(IAvnResourceValue* self, uint16_t** p0); /* slot 7 */
    AvnHResult (AVN_CALL *get_color)(IAvnResourceValue* self, int32_t* p0); /* slot 8 */
};
struct IAvnApplicationVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnApplication* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnApplication* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnApplication* self); /* slot 2 */
    AvnHResult (AVN_CALL *run)(IAvnApplication* self, IAvnUnknown* p0); /* slot 3 */
    AvnHResult (AVN_CALL *shutdown)(IAvnApplication* self); /* slot 4 */
    AvnHResult (AVN_CALL *get_requested_theme_variant)(IAvnApplication* self, int32_t* p0); /* slot 5 */
    AvnHResult (AVN_CALL *set_requested_theme_variant)(IAvnApplication* self, int32_t p0); /* slot 6 */
    AvnHResult (AVN_CALL *get_actual_theme_variant)(IAvnApplication* self, int32_t* p0); /* slot 7 */
    AvnHResult (AVN_CALL *try_get_resource)(IAvnApplication* self, const uint16_t* p0, int32_t p1, int32_t* p2, IAvnResourceValue** p3); /* slot 8 */
    AvnHResult (AVN_CALL *start_delay)(IAvnApplication* self, int32_t p0, IAvnAsyncCompletion* p1, int64_t* p2); /* slot 9 */
    AvnHResult (AVN_CALL *start_clipboard_set_text)(IAvnApplication* self, IAvnWindow* p0, const uint16_t* p1, IAvnAsyncCompletion* p2, int64_t* p3); /* slot 10 */
    AvnHResult (AVN_CALL *start_clipboard_get_text)(IAvnApplication* self, IAvnWindow* p0, IAvnAsyncCompletion* p1, int64_t* p2); /* slot 11 */
    AvnHResult (AVN_CALL *cancel_async_operation)(IAvnApplication* self, int64_t p0); /* slot 12 */
    AvnHResult (AVN_CALL *create_rust_vm_window)(IAvnApplication* self, int32_t p0, IAvnRustViewModel* p1, IAvnWindow** p2); /* slot 13 */
    AvnHResult (AVN_CALL *set_value_converter_provider)(IAvnApplication* self, IAvnRustValueConverterProvider* p0); /* slot 14 */
    AvnHResult (AVN_CALL *create_picker_options)(IAvnApplication* self, IAvnFilePickerOptions** p0); /* slot 15 */
    AvnHResult (AVN_CALL *get_storage_capabilities)(IAvnApplication* self, IAvnWindow* p0, int32_t* p1); /* slot 16 */
    AvnHResult (AVN_CALL *start_open_file_picker)(IAvnApplication* self, IAvnWindow* p0, IAvnFilePickerOptions* p1, IAvnStorageCompletion* p2, int64_t* p3); /* slot 17 */
    AvnHResult (AVN_CALL *start_open_folder_picker)(IAvnApplication* self, IAvnWindow* p0, IAvnFilePickerOptions* p1, IAvnStorageCompletion* p2, int64_t* p3); /* slot 18 */
    AvnHResult (AVN_CALL *start_save_file_picker)(IAvnApplication* self, IAvnWindow* p0, IAvnFilePickerOptions* p1, IAvnStorageCompletion* p2, int64_t* p3); /* slot 19 */
    AvnHResult (AVN_CALL *subscribe_file_drop)(IAvnApplication* self, IAvnControl* p0, int32_t p1, IAvnFileDropHandler* p2, int64_t* p3); /* slot 20 */
    AvnHResult (AVN_CALL *unsubscribe_file_drop)(IAvnApplication* self, int64_t p0); /* slot 21 */
    AvnHResult (AVN_CALL *clear_startup_arguments)(IAvnApplication* self); /* slot 22 */
    AvnHResult (AVN_CALL *add_startup_argument)(IAvnApplication* self, const uint16_t* p0); /* slot 23 */
    AvnHResult (AVN_CALL *get_startup_argument_count)(IAvnApplication* self, int32_t* p0); /* slot 24 */
    AvnHResult (AVN_CALL *get_startup_argument)(IAvnApplication* self, int32_t p0, uint16_t** p1); /* slot 25 */
    AvnHResult (AVN_CALL *get_activation_items)(IAvnApplication* self, IAvnStorageItemList** p0); /* slot 26 */
    AvnHResult (AVN_CALL *advise_activation)(IAvnApplication* self, IAvnActivationHandler* p0, int64_t* p1); /* slot 27 */
    AvnHResult (AVN_CALL *unadvise_activation)(IAvnApplication* self, int64_t p0); /* slot 28 */
    AvnHResult (AVN_CALL *create_clipboard_data)(IAvnApplication* self, IAvnClipboardData** p0); /* slot 29 */
    AvnHResult (AVN_CALL *get_clipboard_capabilities)(IAvnApplication* self, IAvnWindow* p0, int32_t* p1); /* slot 30 */
    AvnHResult (AVN_CALL *start_clipboard_write)(IAvnApplication* self, IAvnWindow* p0, IAvnClipboardData* p1, IAvnAsyncCompletion* p2, int64_t* p3); /* slot 31 */
    AvnHResult (AVN_CALL *start_clipboard_clear)(IAvnApplication* self, IAvnWindow* p0, IAvnAsyncCompletion* p1, int64_t* p2); /* slot 32 */
    AvnHResult (AVN_CALL *start_clipboard_read_files)(IAvnApplication* self, IAvnWindow* p0, IAvnStorageCompletion* p1, int64_t* p2); /* slot 33 */
    AvnHResult (AVN_CALL *start_show_dialog)(IAvnApplication* self, IAvnWindow* p0, IAvnWindow* p1, IAvnAsyncCompletion* p2, int64_t* p3); /* slot 34 */
    AvnHResult (AVN_CALL *set_shutdown_mode)(IAvnApplication* self, int32_t p0); /* slot 35 */
    AvnHResult (AVN_CALL *create_rust_vm_tray)(IAvnApplication* self, int32_t p0, IAvnRustViewModel* p1); /* slot 36 */
    AvnHResult (AVN_CALL *get_platform_handle)(IAvnApplication* self, IAvnWindow* p0, int64_t* p1); /* slot 37 */
    AvnHResult (AVN_CALL *set_window_topmost)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 38 */
    AvnHResult (AVN_CALL *set_window_transparent)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 39 */
    AvnHResult (AVN_CALL *set_window_excluded_from_capture)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 40 */
    AvnHResult (AVN_CALL *create_pixel_surface)(IAvnApplication* self, IAvnPixelSurfaceHandler* p0, IAvnPixelSurface** p1); /* slot 41 */
    AvnHResult (AVN_CALL *create_tray_icon)(IAvnApplication* self, IAvnShellTrayHandler* p0, IAvnShellTray** p1); /* slot 42 */
    AvnHResult (AVN_CALL *get_native_window_handle)(IAvnApplication* self, IAvnWindow* p0, int64_t* p1, int32_t* p2); /* slot 43 */
    AvnHResult (AVN_CALL *get_macos_window_number)(IAvnApplication* self, IAvnWindow* p0, int32_t* p1); /* slot 44 */
    AvnHResult (AVN_CALL *set_macos_window_ignores_mouse_events)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 45 */
    AvnHResult (AVN_CALL *show_window)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 46 */
    AvnHResult (AVN_CALL *activate_window)(IAvnApplication* self, IAvnWindow* p0); /* slot 47 */
    AvnHResult (AVN_CALL *set_window_overlay_popups)(IAvnApplication* self, IAvnWindow* p0, int32_t p1); /* slot 48 */
    AvnHResult (AVN_CALL *set_native_popup_gate)(IAvnApplication* self, IAvnWindow* p0, IAvnNativePopupHandler* p1); /* slot 49 */
    AvnHResult (AVN_CALL *acknowledge_native_popup)(IAvnApplication* self, int64_t p0); /* slot 50 */
    AvnHResult (AVN_CALL *set_termination_handler)(IAvnApplication* self, IAvnTerminationHandler* p0); /* slot 51 */
    AvnHResult (AVN_CALL *complete_termination)(IAvnApplication* self, int64_t p0, int32_t p1); /* slot 52 */
    AvnHResult (AVN_CALL *set_file_drag_handler)(IAvnApplication* self, IAvnControl* p0, IAvnFileDragHandler* p1); /* slot 53 */
    AvnHResult (AVN_CALL *complete_file_drag)(IAvnApplication* self, int64_t p0, const uint16_t* p1); /* slot 54 */
    AvnHResult (AVN_CALL *cancel_file_drag)(IAvnApplication* self, int64_t p0); /* slot 55 */
    AvnHResult (AVN_CALL *set_main_view)(IAvnApplication* self, IAvnControl* p0); /* slot 56 */
    AvnHResult (AVN_CALL *set_application_name)(IAvnApplication* self, const uint16_t* p0); /* slot 57 */
    AvnHResult (AVN_CALL *create_native_menu)(IAvnApplication* self, IAvnNativeMenuHandler* p0, IAvnNativeMenu** p1); /* slot 58 */
    AvnHResult (AVN_CALL *set_application_menu)(IAvnApplication* self, IAvnNativeMenu* p0); /* slot 59 */
    AvnHResult (AVN_CALL *set_window_menu)(IAvnApplication* self, IAvnWindow* p0, IAvnNativeMenu* p1); /* slot 60 */
    AvnHResult (AVN_CALL *is_native_menu_exported)(IAvnApplication* self, IAvnWindow* p0, int32_t* p1); /* slot 61 */
    AvnHResult (AVN_CALL *create_native_menu_bar)(IAvnApplication* self, IAvnControl** p0); /* slot 62 */
    AvnHResult (AVN_CALL *apply_styles)(IAvnApplication* self, IAvnControl* p0, const uint16_t* p1, int64_t* p2); /* slot 63 */
    AvnHResult (AVN_CALL *remove_styles)(IAvnApplication* self, int64_t p0); /* slot 64 */
    AvnHResult (AVN_CALL *add_window_key_binding)(IAvnApplication* self, IAvnWindow* p0, const uint16_t* p1, IAvnCommand* p2, AvnVariant p3, int64_t* p4); /* slot 65 */
    AvnHResult (AVN_CALL *remove_window_key_binding)(IAvnApplication* self, IAvnWindow* p0, int64_t p1); /* slot 66 */
    AvnHResult (AVN_CALL *set_macos_background)(IAvnApplication* self, int32_t p0); /* slot 67 */
    AvnHResult (AVN_CALL *promote_macos_to_foreground)(IAvnApplication* self); /* slot 68 */
    AvnHResult (AVN_CALL *get_system_culture)(IAvnApplication* self, uint16_t** p0); /* slot 69 */
    AvnHResult (AVN_CALL *get_current_culture)(IAvnApplication* self, uint16_t** p0); /* slot 70 */
    AvnHResult (AVN_CALL *get_current_ui_culture)(IAvnApplication* self, uint16_t** p0); /* slot 71 */
    AvnHResult (AVN_CALL *set_current_culture)(IAvnApplication* self, const uint16_t* p0, const uint16_t* p1); /* slot 72 */
    AvnHResult (AVN_CALL *set_application_resource)(IAvnApplication* self, const uint16_t* p0, AvnVariant p1); /* slot 73 */
    AvnHResult (AVN_CALL *get_theme)(IAvnApplication* self, uint16_t** p0); /* slot 74 */
    AvnHResult (AVN_CALL *set_theme)(IAvnApplication* self, const uint16_t* p0); /* slot 75 */
    AvnHResult (AVN_CALL *describe_visual_tree)(IAvnApplication* self, IAvnWindow* p0, uint16_t** p1); /* slot 76 */
    AvnHResult (AVN_CALL *capture_window)(IAvnApplication* self, IAvnWindow* p0, const uint16_t* p1); /* slot 77 */
    AvnHResult (AVN_CALL *start_offscreen)(IAvnApplication* self, IAvnAppHandler* p0); /* slot 78 */
    AvnHResult (AVN_CALL *create_offscreen_view)(IAvnApplication* self, IAvnControl* p0, int32_t p1, int32_t p2, double p3, IAvnOffscreenView** p4); /* slot 79 */
    AvnHResult (AVN_CALL *set_renderers)(IAvnApplication* self, const uint16_t* p0); /* slot 80 */
};
struct IAvnAsyncCompletionVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnAsyncCompletion* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnAsyncCompletion* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnAsyncCompletion* self); /* slot 2 */
    AvnHResult (AVN_CALL *complete)(IAvnAsyncCompletion* self, int64_t p0, int32_t p1, int32_t p2, int64_t p3, double p4, const uint16_t* p5, const uint16_t* p6); /* slot 3 */
};
struct IAvnClipboardDataVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnClipboardData* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnClipboardData* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnClipboardData* self); /* slot 2 */
    AvnHResult (AVN_CALL *set_text)(IAvnClipboardData* self, const uint16_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *add_file_uri)(IAvnClipboardData* self, const uint16_t* p0); /* slot 4 */
};
struct IAvnActionVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnAction* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnAction* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnAction* self); /* slot 2 */
    AvnHResult (AVN_CALL *invoke)(IAvnAction* self); /* slot 3 */
};
struct IAvnDispatcherVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnDispatcher* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnDispatcher* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnDispatcher* self); /* slot 2 */
    AvnHResult (AVN_CALL *check_access)(IAvnDispatcher* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *post)(IAvnDispatcher* self, IAvnAction* p0); /* slot 4 */
};
struct IAvnEchoVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnEcho* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnEcho* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnEcho* self); /* slot 2 */
    AvnHResult (AVN_CALL *ping)(IAvnEcho* self, int32_t p0, int32_t* p1); /* slot 3 */
    AvnHResult (AVN_CALL *echo_string)(IAvnEcho* self, const uint16_t* p0, uint16_t** p1); /* slot 4 */
    AvnHResult (AVN_CALL *fail)(IAvnEcho* self); /* slot 5 */
};
struct IAvnActivationFactoryVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnActivationFactory* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnActivationFactory* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnActivationFactory* self); /* slot 2 */
    AvnHResult (AVN_CALL *create_echo)(IAvnActivationFactory* self, IAvnEcho** p0); /* slot 3 */
    AvnHResult (AVN_CALL *create_application)(IAvnActivationFactory* self, IAvnApplication** p0); /* slot 4 */
    AvnHResult (AVN_CALL *create_control_factory)(IAvnActivationFactory* self, IAvnControlFactory** p0); /* slot 5 */
    AvnHResult (AVN_CALL *create_dispatcher)(IAvnActivationFactory* self, IAvnDispatcher** p0); /* slot 6 */
};
struct IAvnNativeMenuVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnNativeMenu* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnNativeMenu* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnNativeMenu* self); /* slot 2 */
    AvnHResult (AVN_CALL *clear_menu)(IAvnNativeMenu* self); /* slot 3 */
    AvnHResult (AVN_CALL *add_menu_item)(IAvnNativeMenu* self, int32_t p0, int32_t p1, int32_t p2, const uint16_t* p3, const uint16_t* p4, int32_t p5); /* slot 4 */
    AvnHResult (AVN_CALL *update_menu_item)(IAvnNativeMenu* self, int32_t p0, const uint16_t* p1, int32_t p2); /* slot 5 */
};
struct IAvnNativeMenuHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnNativeMenuHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnNativeMenuHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnNativeMenuHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_menu_item)(IAvnNativeMenuHandler* self, int32_t p0); /* slot 3 */
};
struct IAvnPixelSurfaceVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnPixelSurface* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnPixelSurface* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnPixelSurface* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_control)(IAvnPixelSurface* self, IAvnControl** p0); /* slot 3 */
    AvnHResult (AVN_CALL *set_layer)(IAvnPixelSurface* self, int32_t p0, int32_t p1, int32_t p2, int32_t p3); /* slot 4 */
    AvnHResult (AVN_CALL *write_layer)(IAvnPixelSurface* self, int32_t p0, int32_t p1, int32_t p2, int32_t p3, int32_t p4, u8* p5, int32_t p6); /* slot 5 */
    AvnHResult (AVN_CALL *place_layer)(IAvnPixelSurface* self, int32_t p0, double p1, double p2, double p3, double p4, int32_t p5, int32_t p6, double p7); /* slot 6 */
    AvnHResult (AVN_CALL *set_background)(IAvnPixelSurface* self, uint32_t p0); /* slot 7 */
    AvnHResult (AVN_CALL *set_cursor)(IAvnPixelSurface* self, int32_t p0); /* slot 8 */
    AvnHResult (AVN_CALL *set_desired_size)(IAvnPixelSurface* self, double p0, double p1); /* slot 9 */
    AvnHResult (AVN_CALL *focus)(IAvnPixelSurface* self); /* slot 10 */
    AvnHResult (AVN_CALL *get_metrics)(IAvnPixelSurface* self, double* p0, double* p1, double* p2); /* slot 11 */
    AvnHResult (AVN_CALL *detach)(IAvnPixelSurface* self); /* slot 12 */
};
struct IAvnPixelSurfaceHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnPixelSurfaceHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnPixelSurfaceHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnPixelSurfaceHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_pointer)(IAvnPixelSurfaceHandler* self, int32_t p0, double p1, double p2, int32_t p3, int32_t p4, int32_t p5, int32_t p6, double p7, double p8, int32_t* p9); /* slot 3 */
    AvnHResult (AVN_CALL *on_key)(IAvnPixelSurfaceHandler* self, int32_t p0, int32_t p1, int32_t p2, int32_t p3, const uint16_t* p4, int32_t* p5); /* slot 4 */
    AvnHResult (AVN_CALL *on_text_input)(IAvnPixelSurfaceHandler* self, const uint16_t* p0, int32_t* p1); /* slot 5 */
    AvnHResult (AVN_CALL *on_resize)(IAvnPixelSurfaceHandler* self, double p0, double p1, double p2); /* slot 6 */
};
struct IAvnShellTrayVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnShellTray* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnShellTray* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnShellTray* self); /* slot 2 */
    AvnHResult (AVN_CALL *set_icon)(IAvnShellTray* self, const uint16_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *set_tool_tip)(IAvnShellTray* self, const uint16_t* p0); /* slot 4 */
    AvnHResult (AVN_CALL *set_visible)(IAvnShellTray* self, int32_t p0); /* slot 5 */
    AvnHResult (AVN_CALL *clear_menu)(IAvnShellTray* self); /* slot 6 */
    AvnHResult (AVN_CALL *add_menu_item)(IAvnShellTray* self, int32_t p0, int32_t p1, int32_t p2, const uint16_t* p3, int32_t p4); /* slot 7 */
    AvnHResult (AVN_CALL *update_menu_item)(IAvnShellTray* self, int32_t p0, const uint16_t* p1, int32_t p2); /* slot 8 */
    AvnHResult (AVN_CALL *remove)(IAvnShellTray* self); /* slot 9 */
};
struct IAvnShellTrayHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnShellTrayHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnShellTrayHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnShellTrayHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_activate)(IAvnShellTrayHandler* self); /* slot 3 */
    AvnHResult (AVN_CALL *on_menu_item)(IAvnShellTrayHandler* self, int32_t p0); /* slot 4 */
};
struct IAvnOffscreenViewVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnOffscreenView* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnOffscreenView* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnOffscreenView* self); /* slot 2 */
    AvnHResult (AVN_CALL *resize)(IAvnOffscreenView* self, int32_t p0, int32_t p1, double p2); /* slot 3 */
    AvnHResult (AVN_CALL *get_pixel_size)(IAvnOffscreenView* self, int32_t* p0, int32_t* p1); /* slot 4 */
    AvnHResult (AVN_CALL *render)(IAvnOffscreenView* self, u8* p0, int32_t p1, int32_t p2, int32_t* p3, int32_t p4, int32_t* p5); /* slot 5 */
    AvnHResult (AVN_CALL *snapshot)(IAvnOffscreenView* self, u8* p0, int32_t p1, int32_t p2); /* slot 6 */
    AvnHResult (AVN_CALL *invalidate)(IAvnOffscreenView* self); /* slot 7 */
    AvnHResult (AVN_CALL *pointer_move)(IAvnOffscreenView* self, double p0, double p1); /* slot 8 */
    AvnHResult (AVN_CALL *pointer_button)(IAvnOffscreenView* self, double p0, double p1, int32_t p2, int32_t p3); /* slot 9 */
    AvnHResult (AVN_CALL *pointer_leave)(IAvnOffscreenView* self); /* slot 10 */
    AvnHResult (AVN_CALL *hit_test)(IAvnOffscreenView* self, double p0, double p1, uint16_t** p2); /* slot 11 */
    AvnHResult (AVN_CALL *find_control)(IAvnOffscreenView* self, const uint16_t* p0, IAvnControl** p1); /* slot 12 */
    AvnHResult (AVN_CALL *focus)(IAvnOffscreenView* self, IAvnControl* p0); /* slot 13 */
    AvnHResult (AVN_CALL *update)(IAvnOffscreenView* self); /* slot 14 */
    AvnHResult (AVN_CALL *close)(IAvnOffscreenView* self); /* slot 15 */
};
struct IAvnRustVmSinkVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustVmSink* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustVmSink* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustVmSink* self); /* slot 2 */
    AvnHResult (AVN_CALL *set_string)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1); /* slot 3 */
    AvnHResult (AVN_CALL *set_integer)(IAvnRustVmSink* self, int32_t p0, int64_t p1); /* slot 4 */
    AvnHResult (AVN_CALL *set_boolean)(IAvnRustVmSink* self, int32_t p0, int32_t p1); /* slot 5 */
    AvnHResult (AVN_CALL *set_double)(IAvnRustVmSink* self, int32_t p0, double p1); /* slot 6 */
    AvnHResult (AVN_CALL *add_string)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1); /* slot 7 */
    AvnHResult (AVN_CALL *set_null)(IAvnRustVmSink* self, int32_t p0); /* slot 8 */
    AvnHResult (AVN_CALL *set_model)(IAvnRustVmSink* self, int32_t p0, IAvnRustViewModel* p1); /* slot 9 */
    AvnHResult (AVN_CALL *add_model)(IAvnRustVmSink* self, int32_t p0, IAvnRustViewModel* p1); /* slot 10 */
    AvnHResult (AVN_CALL *insert_string)(IAvnRustVmSink* self, int32_t p0, int32_t p1, const uint16_t* p2); /* slot 11 */
    AvnHResult (AVN_CALL *insert_model)(IAvnRustVmSink* self, int32_t p0, int32_t p1, IAvnRustViewModel* p2); /* slot 12 */
    AvnHResult (AVN_CALL *replace_string)(IAvnRustVmSink* self, int32_t p0, int32_t p1, const uint16_t* p2); /* slot 13 */
    AvnHResult (AVN_CALL *replace_model)(IAvnRustVmSink* self, int32_t p0, int32_t p1, IAvnRustViewModel* p2); /* slot 14 */
    AvnHResult (AVN_CALL *remove_at)(IAvnRustVmSink* self, int32_t p0, int32_t p1); /* slot 15 */
    AvnHResult (AVN_CALL *move_item)(IAvnRustVmSink* self, int32_t p0, int32_t p1, int32_t p2); /* slot 16 */
    AvnHResult (AVN_CALL *clear_collection)(IAvnRustVmSink* self, int32_t p0); /* slot 17 */
    AvnHResult (AVN_CALL *set_command_enabled)(IAvnRustVmSink* self, int32_t p0, int32_t p1); /* slot 18 */
    AvnHResult (AVN_CALL *set_property_error)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1); /* slot 19 */
    AvnHResult (AVN_CALL *submit_batch)(IAvnRustVmSink* self, IAvnRustVmUpdateBatch* p0); /* slot 20 */
    AvnHResult (AVN_CALL *map_set_string)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2, const uint16_t* p3); /* slot 21 */
    AvnHResult (AVN_CALL *map_set_integer)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2, int64_t p3); /* slot 22 */
    AvnHResult (AVN_CALL *map_set_boolean)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2, int32_t p3); /* slot 23 */
    AvnHResult (AVN_CALL *map_set_double)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2, double p3); /* slot 24 */
    AvnHResult (AVN_CALL *map_set_model)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2, IAvnRustViewModel* p3); /* slot 25 */
    AvnHResult (AVN_CALL *map_remove)(IAvnRustVmSink* self, int32_t p0, const uint16_t* p1, int64_t p2); /* slot 26 */
    AvnHResult (AVN_CALL *map_clear)(IAvnRustVmSink* self, int32_t p0); /* slot 27 */
    AvnHResult (AVN_CALL *set_command_progress)(IAvnRustVmSink* self, int32_t p0, int32_t p1, double p2, const uint16_t* p3); /* slot 28 */
    AvnHResult (AVN_CALL *set_command_result)(IAvnRustVmSink* self, int32_t p0, IAvnRustViewModel* p1); /* slot 29 */
    AvnHResult (AVN_CALL *set_command_running)(IAvnRustVmSink* self, int32_t p0, int32_t p1); /* slot 30 */
    AvnHResult (AVN_CALL *publish_range)(IAvnRustVmSink* self, IAvnRustVmRangeBatch* p0); /* slot 31 */
    AvnHResult (AVN_CALL *add_integer)(IAvnRustVmSink* self, int32_t p0, int64_t p1); /* slot 32 */
    AvnHResult (AVN_CALL *insert_integer)(IAvnRustVmSink* self, int32_t p0, int32_t p1, int64_t p2); /* slot 33 */
    AvnHResult (AVN_CALL *replace_integer)(IAvnRustVmSink* self, int32_t p0, int32_t p1, int64_t p2); /* slot 34 */
    AvnHResult (AVN_CALL *add_double)(IAvnRustVmSink* self, int32_t p0, double p1); /* slot 35 */
    AvnHResult (AVN_CALL *insert_double)(IAvnRustVmSink* self, int32_t p0, int32_t p1, double p2); /* slot 36 */
    AvnHResult (AVN_CALL *replace_double)(IAvnRustVmSink* self, int32_t p0, int32_t p1, double p2); /* slot 37 */
    AvnHResult (AVN_CALL *get_capabilities)(IAvnRustVmSink* self, int32_t* p0); /* slot 38 */
};
struct IAvnRustVmUpdateBatchVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustVmUpdateBatch* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustVmUpdateBatch* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustVmUpdateBatch* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_generation)(IAvnRustVmUpdateBatch* self, int64_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_operation_count)(IAvnRustVmUpdateBatch* self, int32_t* p0); /* slot 4 */
    AvnHResult (AVN_CALL *get_operation)(IAvnRustVmUpdateBatch* self, int32_t p0, IAvnRustVmUpdateOperation** p1); /* slot 5 */
    AvnHResult (AVN_CALL *get_snapshot_item_count)(IAvnRustVmUpdateBatch* self, int32_t p0, int32_t* p1); /* slot 6 */
    AvnHResult (AVN_CALL *get_snapshot_string_length)(IAvnRustVmUpdateBatch* self, int32_t p0, int32_t p1, int32_t* p2); /* slot 7 */
    AvnHResult (AVN_CALL *copy_snapshot_string)(IAvnRustVmUpdateBatch* self, int32_t p0, int32_t p1, uint16_t* p2, int32_t p3); /* slot 8 */
    AvnHResult (AVN_CALL *get_snapshot_model)(IAvnRustVmUpdateBatch* self, int32_t p0, int32_t p1, IAvnRustViewModel** p2); /* slot 9 */
    AvnHResult (AVN_CALL *complete)(IAvnRustVmUpdateBatch* self, int32_t p0, int32_t p1); /* slot 10 */
    AvnHResult (AVN_CALL *commit_ownership)(IAvnRustVmUpdateBatch* self); /* slot 11 */
};
struct IAvnRustVmUpdateOperationVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustVmUpdateOperation* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustVmUpdateOperation* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustVmUpdateOperation* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_kind)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_target_id)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 4 */
    AvnHResult (AVN_CALL *get_index)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 5 */
    AvnHResult (AVN_CALL *get_index2)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 6 */
    AvnHResult (AVN_CALL *get_integer)(IAvnRustVmUpdateOperation* self, int64_t* p0); /* slot 7 */
    AvnHResult (AVN_CALL *get_double)(IAvnRustVmUpdateOperation* self, double* p0); /* slot 8 */
    AvnHResult (AVN_CALL *get_boolean)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 9 */
    AvnHResult (AVN_CALL *get_text_length)(IAvnRustVmUpdateOperation* self, int32_t* p0); /* slot 10 */
    AvnHResult (AVN_CALL *copy_text)(IAvnRustVmUpdateOperation* self, uint16_t* p0, int32_t p1); /* slot 11 */
    AvnHResult (AVN_CALL *get_model)(IAvnRustVmUpdateOperation* self, IAvnRustViewModel** p0); /* slot 12 */
};
struct IAvnRustRangeSourceVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustRangeSource* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustRangeSource* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustRangeSource* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_range_state)(IAvnRustRangeSource* self, int32_t p0, int64_t* p1, int64_t* p2); /* slot 3 */
    AvnHResult (AVN_CALL *request_range)(IAvnRustRangeSource* self, int32_t p0, int64_t p1, int32_t p2, int64_t p3, int32_t* p4, int64_t* p5); /* slot 4 */
};
struct IAvnRustViewModelVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustViewModel* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustViewModel* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustViewModel* self); /* slot 2 */
    AvnHResult (AVN_CALL *attach)(IAvnRustViewModel* self, IAvnRustVmSink* p0); /* slot 3 */
    AvnHResult (AVN_CALL *detach)(IAvnRustViewModel* self); /* slot 4 */
    AvnHResult (AVN_CALL *set_string)(IAvnRustViewModel* self, int32_t p0, const uint16_t* p1); /* slot 5 */
    AvnHResult (AVN_CALL *set_integer)(IAvnRustViewModel* self, int32_t p0, int64_t p1); /* slot 6 */
    AvnHResult (AVN_CALL *set_boolean)(IAvnRustViewModel* self, int32_t p0, int32_t p1); /* slot 7 */
    AvnHResult (AVN_CALL *set_double)(IAvnRustViewModel* self, int32_t p0, double p1); /* slot 8 */
    AvnHResult (AVN_CALL *execute)(IAvnRustViewModel* self, int32_t p0, const uint16_t* p1); /* slot 9 */
    AvnHResult (AVN_CALL *begin_async)(IAvnRustViewModel* self, int32_t p0, const uint16_t* p1); /* slot 10 */
    AvnHResult (AVN_CALL *begin_async_tracked)(IAvnRustViewModel* self, int32_t p0, const uint16_t* p1, int64_t* p2); /* slot 11 */
    AvnHResult (AVN_CALL *cancel_async)(IAvnRustViewModel* self, int32_t p0, int64_t p1); /* slot 12 */
};
struct IAvnRustVmRangeBatchVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustVmRangeBatch* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustVmRangeBatch* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustVmRangeBatch* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_kind)(IAvnRustVmRangeBatch* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_collection_id)(IAvnRustVmRangeBatch* self, int32_t* p0); /* slot 4 */
    AvnHResult (AVN_CALL *get_generation)(IAvnRustVmRangeBatch* self, int64_t* p0); /* slot 5 */
    AvnHResult (AVN_CALL *get_total_count)(IAvnRustVmRangeBatch* self, int64_t* p0); /* slot 6 */
    AvnHResult (AVN_CALL *get_offset)(IAvnRustVmRangeBatch* self, int64_t* p0); /* slot 7 */
    AvnHResult (AVN_CALL *get_item_count)(IAvnRustVmRangeBatch* self, int32_t* p0); /* slot 8 */
    AvnHResult (AVN_CALL *get_item_model)(IAvnRustVmRangeBatch* self, int32_t p0, IAvnRustViewModel** p1); /* slot 9 */
    AvnHResult (AVN_CALL *get_item_string_length)(IAvnRustVmRangeBatch* self, int32_t p0, int32_t* p1); /* slot 10 */
    AvnHResult (AVN_CALL *copy_item_string)(IAvnRustVmRangeBatch* self, int32_t p0, uint16_t* p1, int32_t p2); /* slot 11 */
    AvnHResult (AVN_CALL *complete)(IAvnRustVmRangeBatch* self, int32_t p0, int32_t p1); /* slot 12 */
};
struct IAvnStorageItemVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnStorageItem* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnStorageItem* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnStorageItem* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_kind)(IAvnStorageItem* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_name)(IAvnStorageItem* self, uint16_t** p0); /* slot 4 */
    AvnHResult (AVN_CALL *get_uri)(IAvnStorageItem* self, uint16_t** p0); /* slot 5 */
    AvnHResult (AVN_CALL *try_get_local_path)(IAvnStorageItem* self, int32_t* p0, uint16_t** p1); /* slot 6 */
};
struct IAvnStorageItemListVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnStorageItemList* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnStorageItemList* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnStorageItemList* self); /* slot 2 */
    AvnHResult (AVN_CALL *get_count)(IAvnStorageItemList* self, int32_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *get_item)(IAvnStorageItemList* self, int32_t p0, IAvnStorageItem** p1); /* slot 4 */
};
struct IAvnFilePickerOptionsVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnFilePickerOptions* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnFilePickerOptions* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnFilePickerOptions* self); /* slot 2 */
    AvnHResult (AVN_CALL *set_title)(IAvnFilePickerOptions* self, const uint16_t* p0); /* slot 3 */
    AvnHResult (AVN_CALL *set_allow_multiple)(IAvnFilePickerOptions* self, int32_t p0); /* slot 4 */
    AvnHResult (AVN_CALL *set_suggested_file_name)(IAvnFilePickerOptions* self, const uint16_t* p0); /* slot 5 */
    AvnHResult (AVN_CALL *set_suggested_start_location)(IAvnFilePickerOptions* self, const uint16_t* p0); /* slot 6 */
    AvnHResult (AVN_CALL *set_suggested_start_well_known_folder)(IAvnFilePickerOptions* self, int32_t p0); /* slot 7 */
    AvnHResult (AVN_CALL *set_default_extension)(IAvnFilePickerOptions* self, const uint16_t* p0); /* slot 8 */
    AvnHResult (AVN_CALL *set_show_overwrite_prompt)(IAvnFilePickerOptions* self, int32_t p0); /* slot 9 */
    AvnHResult (AVN_CALL *add_file_type)(IAvnFilePickerOptions* self, const uint16_t* p0, int32_t* p1); /* slot 10 */
    AvnHResult (AVN_CALL *add_file_type_pattern)(IAvnFilePickerOptions* self, int32_t p0, const uint16_t* p1); /* slot 11 */
    AvnHResult (AVN_CALL *add_file_type_mime_type)(IAvnFilePickerOptions* self, int32_t p0, const uint16_t* p1); /* slot 12 */
    AvnHResult (AVN_CALL *add_file_type_apple_uniform_type_identifier)(IAvnFilePickerOptions* self, int32_t p0, const uint16_t* p1); /* slot 13 */
    AvnHResult (AVN_CALL *set_suggested_file_type_index)(IAvnFilePickerOptions* self, int32_t p0); /* slot 14 */
};
struct IAvnStorageCompletionVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnStorageCompletion* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnStorageCompletion* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnStorageCompletion* self); /* slot 2 */
    AvnHResult (AVN_CALL *complete)(IAvnStorageCompletion* self, int64_t p0, int32_t p1, int32_t p2, IAvnStorageItemList* p3, const uint16_t* p4); /* slot 3 */
};
struct IAvnFileDropHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnFileDropHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnFileDropHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnFileDropHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_drag_event)(IAvnFileDropHandler* self, int64_t p0, int32_t p1, int32_t p2, int32_t p3, IAvnStorageItemList* p4); /* slot 3 */
};
struct IAvnActivationHandlerVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnActivationHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnActivationHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnActivationHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *on_activated)(IAvnActivationHandler* self, int32_t p0, IAvnStorageItemList* p1); /* slot 3 */
};
struct IAvnRustValueConverterProviderVtbl {
    AvnHResult (AVN_CALL *query_interface)(IAvnRustValueConverterProvider* self); /* slot 0 */
    AvnHResult (AVN_CALL *add_ref)(IAvnRustValueConverterProvider* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnRustValueConverterProvider* self); /* slot 2 */
    AvnHResult (AVN_CALL *convert)(IAvnRustValueConverterProvider* self, int32_t p0, int32_t p1, int32_t p2, int64_t p3, double p4, int32_t p5, const uint16_t* p6, int32_t p7, int64_t p8, double p9, int32_t p10, const uint16_t* p11, int32_t p12, const uint16_t* p13, int32_t* p14, int64_t* p15, double* p16, int32_t* p17, uint16_t** p18, uint16_t** p19); /* slot 3 */
};
struct IAvnFileDragHandlerVtbl {
    AvnHResult (AVN_CALL *query)(IAvnFileDragHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add)(IAvnFileDragHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnFileDragHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *preparing)(IAvnFileDragHandler* self, int64_t p0); /* slot 3 */
    AvnHResult (AVN_CALL *completed)(IAvnFileDragHandler* self, int64_t p0, int32_t p1, int32_t p2); /* slot 4 */
};
struct IAvnNativePopupHandlerVtbl {
    AvnHResult (AVN_CALL *query)(IAvnNativePopupHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add)(IAvnNativePopupHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnNativePopupHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *preparing)(IAvnNativePopupHandler* self, int64_t p0, int32_t p1); /* slot 3 */
    AvnHResult (AVN_CALL *closed)(IAvnNativePopupHandler* self, int64_t p0); /* slot 4 */
};
struct IAvnTerminationHandlerVtbl {
    AvnHResult (AVN_CALL *query)(IAvnTerminationHandler* self); /* slot 0 */
    AvnHResult (AVN_CALL *add)(IAvnTerminationHandler* self); /* slot 1 */
    AvnHResult (AVN_CALL *release)(IAvnTerminationHandler* self); /* slot 2 */
    AvnHResult (AVN_CALL *requested)(IAvnTerminationHandler* self, int64_t p0, int32_t p1); /* slot 3 */
};
