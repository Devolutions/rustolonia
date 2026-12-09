import re, sys, os

src = sys.argv[1]
MAP = [
    ('app_handler.rs', 'IAvnAppHandlerVtbl', 'IAvnAppHandler'),
    ('application.rs', 'IAvnResourceValueVtbl', 'IAvnResourceValue'),
    ('application.rs', 'IAvnApplicationVtbl', 'IAvnApplication'),
    ('async_completion.rs', 'IAvnAsyncCompletionVtbl', 'IAvnAsyncCompletion'),
    ('clipboard.rs', 'IAvnClipboardDataVtbl', 'IAvnClipboardData'),
    ('dispatcher.rs', 'IAvnActionVtbl', 'IAvnAction'),
    ('dispatcher.rs', 'IAvnDispatcherVtbl', 'IAvnDispatcher'),
    ('echo.rs', 'IAvnEchoVtbl', 'IAvnEcho'),
    ('factory.rs', 'IAvnActivationFactoryVtbl', 'IAvnActivationFactory'),
    ('native_menu.rs', 'IAvnNativeMenuVtbl', 'IAvnNativeMenu'),
    ('native_menu.rs', 'IAvnNativeMenuHandlerVtbl', 'IAvnNativeMenuHandler'),
    ('pixel_surface.rs', 'IAvnPixelSurfaceVtbl', 'IAvnPixelSurface'),
    ('pixel_surface.rs', 'IAvnPixelSurfaceHandlerVtbl', 'IAvnPixelSurfaceHandler'),
    ('pixel_surface.rs', 'IAvnShellTrayVtbl', 'IAvnShellTray'),
    ('pixel_surface.rs', 'IAvnShellTrayHandlerVtbl', 'IAvnShellTrayHandler'),
    ('offscreen.rs', 'IAvnOffscreenViewVtbl', 'IAvnOffscreenView'),
    ('rust_vm.rs', 'IAvnRustVmSinkVtbl', 'IAvnRustVmSink'),
    ('rust_vm.rs', 'IAvnRustVmUpdateBatchVtbl', 'IAvnRustVmUpdateBatch'),
    ('rust_vm.rs', 'IAvnRustVmUpdateOperationVtbl', 'IAvnRustVmUpdateOperation'),
    ('rust_vm.rs', 'IAvnRustRangeSourceVtbl', 'IAvnRustRangeSource'),
    ('rust_vm.rs', 'IAvnRustViewModelVtbl', 'IAvnRustViewModel'),
    ('rust_vm.rs', 'IAvnRustVmRangeBatchVtbl', 'IAvnRustVmRangeBatch'),
    ('storage.rs', 'IAvnStorageItemVtbl', 'IAvnStorageItem'),
    ('storage.rs', 'IAvnStorageItemListVtbl', 'IAvnStorageItemList'),
    ('storage.rs', 'IAvnFilePickerOptionsVtbl', 'IAvnFilePickerOptions'),
    ('storage.rs', 'IAvnStorageCompletionVtbl', 'IAvnStorageCompletion'),
    ('storage.rs', 'IAvnFileDropHandlerVtbl', 'IAvnFileDropHandler'),
    ('storage.rs', 'IAvnActivationHandlerVtbl', 'IAvnActivationHandler'),
    ('value_converter.rs', 'IAvnRustValueConverterProviderVtbl', 'IAvnRustValueConverterProvider'),
    ('file_drag.rs', 'HandlerVtbl', 'IAvnFileDragHandler'),
    ('popup_gate.rs', 'HandlerVtbl', 'IAvnNativePopupHandler'),
    ('termination.rs', 'HandlerVtbl', 'IAvnTerminationHandler'),
]


def split_top(s):
    out, d, cur = [], 0, ''
    for ch in s:
        if ch in '(<[':
            d += 1
        if ch in ')>]':
            d -= 1
        if ch == ',' and d == 0:
            out.append(cur)
            cur = ''
        else:
            cur += ch
    out.append(cur)
    return [x.strip() for x in out if x.strip()]


BASE = {'i32': 'int32_t', 'i64': 'int64_t', 'f64': 'double', 'u16': 'uint16_t', 'u32': 'uint32_t'}


def ctype(t):
    t = ' '.join(t.split())
    t = re.sub(r'(std::ffi::|crate::|sys::|super::)', '', t)
    if t in BASE:
        return BASE[t]
    if t.startswith('Avn'):
        return t
    m = re.fullmatch(r'\*(mut|const) (.*)', t)
    if not m:
        raise Exception('type ' + t)
    const = m.group(1) == 'const'
    inner = m.group(2)
    if inner == 'Guid':
        return 'const AvnGuid*'
    if inner == 'u16':
        return 'const uint16_t*' if const else 'uint16_t*'
    if inner in ('i32', 'i64', 'f64'):
        return BASE[inner] + '*'
    if inner in ('c_void', 'IUnknown'):
        return 'IAvnUnknown*'
    m2 = re.fullmatch(r'\*(mut|const) (.*)', inner)
    if m2:
        i2 = m2.group(2)
        if i2 == 'u16':
            return 'const uint16_t**' if m2.group(1) == 'const' else 'uint16_t**'
        if i2 in ('c_void', 'IUnknown'):
            return 'void**'
        return i2 + '**'
    return inner + '*'


out = ['/* Hand-written interfaces, derived from the vtables in rustolonia-sys/src.',
       '   Regenerate with rustolonia-host/tools/hand_abi.py when they change. */']
for f, s, name in MAP:
    t = open(os.path.join(src, f), encoding='utf8').read()
    m = re.search(r'struct ' + s + r' \{(.*?)\n\}', t, re.S)
    body = '\n'.join(l for l in m.group(1).split('\n')
                     if not l.strip().startswith('//') and not l.strip().startswith('#['))
    body = body.replace('->', '@')
    fields = split_top(body)
    out.append('struct %sVtbl {' % name)
    for i, fld in enumerate(fields):
        fn, ty = fld.split(':', 1)
        fn = fn.strip().replace('pub(crate) ', '').replace('pub ', '')
        if fn == 'match_':
            fn = 'match'
        if i < 3:
            out.append('    AvnHResult (AVN_CALL *%s)(%s* self); /* slot %d */' % (fn, name, i))
            continue
        ty = ' '.join(ty.split())
        if ty == 'StartPicker':
            ty = 'unsafe extern "system" fn(*mut App, *mut IAvnWindow, *mut IAvnFilePickerOptions, *mut IAvnStorageCompletion, *mut i64) @ i32'
        mm = re.search(r'fn\s*\((.*)\)\s*(@\s*(\w+))?\s*$', ty)
        if not mm:
            raise Exception('field %s.%s: %s' % (name, fn, ty))
        ps = split_top(mm.group(1))[1:]
        cs = [ctype(p) for p in ps]
        params = ''.join(', %s p%d' % (c, j) for j, c in enumerate(cs))
        ret = mm.group(3) or 'i32'
        ret = 'AvnHResult' if ret in ('i32', 'HRESULT') else ret
        out.append('    %s (AVN_CALL *%s)(%s* self%s); /* slot %d */' % (ret, fn, name, params, i))
    out.append('};')
print('\n'.join(out))
