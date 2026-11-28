// Starts the NetWasm browser host.
//
// Avalonia's JavaScript (avalonia.js, storage.js) was written for .NET's
// browser runtime: it reaches C# exports, the WebAssembly heap and malloc
// through globalThis.getDotnetRuntime(0). NetWasm has no dotnet.js, so this
// page installs the part of that API Avalonia uses, backed by the module's
// open() exports, before it loads Avalonia's modules.

let app;
let heap = new ArrayBuffer(0);
let resolveExports;
const exportsReady = new Promise(resolve => { resolveExports = resolve; });

// The linear memory's buffer, from a view C# hands over. Growing memory
// detaches it; C# then hands over the new one.
function heapBuffer() {
    if (heap.byteLength === 0 && app !== undefined) {
        app.RustoloniaAttachHeap();
    }
    return heap;
}

// .NET's getAssemblyExports nests exports by namespace and class
// (exports.Avalonia.Browser.Interop.InputHelper.FlushInputSync). NetWasm
// publishes every export under its own unique name, so any path ends at the
// export it names.
const exportsTree = new Proxy(Object.freeze({}), {
    get(_, name) {
        if (name === "then") {
            return undefined;
        }
        return app !== undefined && Object.hasOwn(app, name) ? app[name] : exportsTree;
    },
});

const runtime = Object.freeze({
    async getAssemblyExports() {
        await exportsReady;
        return exportsTree;
    },
    localHeapViewU8: () => new Uint8Array(heapBuffer()),
    localHeapViewI32: () => new Int32Array(heapBuffer()),
    Module: Object.freeze({
        _malloc: size => app.RustoloniaMalloc(size),
    }),
});
globalThis.getDotnetRuntime = () => runtime;

const [{ open }, avalonia, storage] = await Promise.all([
    import("./browser/Avalonia.Host.mjs"),
    import("./_content/Avalonia.Browser/avalonia.js"),
    import("./_content/Avalonia.Browser/storage.js"),
]);

app = await open({
    modules: {
        avalonia,
        storage,
        "rustolonia.netwasm": {
            attachHeap(view) {
                heap = view.buffer;
            },
        },
    },
});
app.failure.then(error => {
    if (error !== undefined) {
        console.error("Rustolonia NetWasm host failed:", error);
    }
});
resolveExports();

const result = app.RustoloniaStart();
if (result < 0) {
    throw new Error(`rustolonia_main failed: 0x${(result >>> 0).toString(16).toUpperCase()}`);
}
