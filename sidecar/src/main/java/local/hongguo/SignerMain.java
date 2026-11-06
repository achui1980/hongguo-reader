package local.hongguo;

import com.fasterxml.jackson.core.JsonParser;
import com.fasterxml.jackson.databind.*;
import com.github.unidbg.AndroidEmulator;
import com.github.unidbg.arm.backend.Unicorn2Factory;
import com.github.unidbg.linux.android.AndroidEmulatorBuilder;
import com.github.unidbg.linux.android.AndroidResolver;
import com.github.unidbg.linux.android.dvm.*;
import com.github.unidbg.linux.android.dvm.array.ArrayObject;
import com.github.unidbg.linux.android.dvm.array.ByteArray;
import com.github.unidbg.linux.android.dvm.wrapper.DvmBoolean;
import com.github.unidbg.linux.android.dvm.wrapper.DvmLong;
import com.github.unidbg.virtualmodule.android.AndroidModule;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.regex.Pattern;

/** One native runtime, sequential exact-input signing, JSONL-only stdout. */
public final class SignerMain {
    private static final int MAX_LINE = 256 * 1024;
    private static final ObjectMapper JSON = new ObjectMapper()
        .enable(JsonParser.Feature.STRICT_DUPLICATE_DETECTION)
        .enable(DeserializationFeature.FAIL_ON_TRAILING_TOKENS);
    private static final Set<String> CALLBACKS = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
        "com/bytedance/mobsec/metasec/ml/MS->b(IIJLjava/lang/String;Ljava/lang/Object;)Ljava/lang/Object;",
        "java/lang/Thread->currentThread()Ljava/lang/Thread;",
        "java/lang/Thread->getName()Ljava/lang/String;",
        "java/lang/Thread->getStackTrace()[Ljava/lang/StackTraceElement;",
        "java/lang/StackTraceElement->getClassName()Ljava/lang/String;",
        "java/lang/StackTraceElement->getMethodName()Ljava/lang/String;",
        "java/lang/Long->longValue()J",
        "java/lang/Boolean->valueOf(Z)Ljava/lang/Boolean;",
        // Existing AbstractJni implementations used by verified M0, not new stubs.
        "java/lang/String->getBytes(Ljava/lang/String;)[B",
        "android/app/Application->getPackageName()Ljava/lang/String;"
    )));

    interface Engine extends AutoCloseable {
        Map<String, String> sign(String url, Map<String, String> headers) throws Exception;
        void close() throws Exception;
    }
    interface Factory { Engine create() throws Exception; }

    public static void main(String[] args) {
        // Capture the real descriptor before dependency initialization. Unidbg and
        // its dependencies can print inputs/stack traces even with verbose=false.
        OutputStream protocol = new FileOutputStream(FileDescriptor.out);
        PrintStream diagnostic = new PrintStream(new FileOutputStream(FileDescriptor.err));
        PrintStream sink = new PrintStream(new OutputStream() { public void write(int b) {} });
        System.setOut(sink);
        System.setErr(sink);
        System.setProperty("org.slf4j.simpleLogger.defaultLogLevel", "off");
        int status = 1;
        try {
            status = serve(System.in, protocol, () -> new NativeEngine(System.getenv()), MAX_LINE);
        } catch (Throwable ignored) {
            diagnostic.println("signer: process failure");
        }
        if (status != 0) diagnostic.println("signer: stopped after failure");
        diagnostic.flush();
        System.exit(status);
    }

    static int serve(InputStream source, OutputStream output, Factory factory, int limit) throws IOException {
        BufferedInputStream input = new BufferedInputStream(source);
        Engine engine = null;
        try {
            while (true) {
                String id = "";
                JsonNode request;
                Map<String, String> headers;
                try {
                    byte[] line = line(input, limit);
                    if (line == null) return 0;
                    request = JSON.readTree(line);
                    if (request == null || !request.isObject()) throw new IOException();
                    JsonNode requestId = request.get("id");
                    if (requestId == null || !requestId.isTextual() || requestId.textValue().isEmpty()
                            || requestId.textValue().length() > 1024) throw new IOException();
                    id = requestId.textValue();
                    if (request.size() != 3 || !request.has("url") || !request.get("url").isTextual()
                            || request.get("url").textValue().isEmpty() || !request.has("headers")) throw new IOException();
                    headers = headers(request.get("headers"));
                } catch (Exception ignored) {
                    error(output, id, "protocol");
                    return 1;
                }
                if (engine == null) {
                    try { engine = factory.create(); }
                    catch (Throwable ignored) { error(output, id, "init"); return 1; }
                }
                try {
                    Map<String, String> result = engine.sign(request.get("url").textValue(), headers);
                    if (result == null || result.isEmpty()) throw new IOException();
                    // Validate native output rather than converting arbitrary values to strings.
                    headers(JSON.valueToTree(result));
                    Map<String, Object> response = new LinkedHashMap<>();
                    response.put("id", id);
                    response.put("headers", result);
                    byte[] bytes = JSON.writeValueAsBytes(response);
                    if (bytes.length + 1 > limit) throw new IOException();
                    output.write(bytes);
                    output.write('\n');
                    output.flush();
                } catch (Throwable ignored) { error(output, id, "sign"); return 1; }
            }
        } finally {
            if (engine != null) {
                try { engine.close(); } catch (Exception ignored) { /* no raw diagnostics */ }
            }
        }
    }

    private static byte[] line(InputStream input, int limit) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        int b;
        while ((b = input.read()) != -1) {
            if (bytes.size() + 1 > limit) throw new IOException();
            if (b == '\n') return bytes.toByteArray();
            bytes.write(b);
        }
        if (bytes.size() != 0) throw new IOException(); // truncated frame
        return null;
    }

    private static Map<String, String> headers(JsonNode node) throws IOException {
        if (!node.isObject()) throw new IOException();
        Map<String, String> result = new LinkedHashMap<>();
        Set<String> seen = new HashSet<>();
        Iterator<Map.Entry<String, JsonNode>> fields = node.fields();
        while (fields.hasNext()) {
            Map.Entry<String, JsonNode> entry = fields.next();
            String name = entry.getKey();
            if (!name.matches("[!#$%&'*+.^_`|~0-9A-Za-z-]+") || !entry.getValue().isTextual()
                    || !seen.add(name.toLowerCase(Locale.ROOT))) throw new IOException();
            String value = entry.getValue().textValue();
            for (int i = 0; i < value.length(); i++) {
                char c = value.charAt(i);
                if ((c < 32 && c != '\t') || c > 126) throw new IOException();
            }
            result.put(name, value);
        }
        return result;
    }

    private static void error(OutputStream output, String id, String kind) throws IOException {
        Map<String, Object> response = new LinkedHashMap<>();
        response.put("id", id);
        Map<String, String> error = new LinkedHashMap<>();
        error.put("kind", kind);
        error.put("message", "signer " + kind + " failure");
        response.put("error", error);
        output.write(JSON.writeValueAsBytes(response));
        output.write('\n');
        output.flush();
    }

    /** M0-verified compatibility callbacks; no guessed fallback responses. */
    private static final class NativeEngine extends AbstractJni implements Engine {
        private static final String CALL = "a(IIJLjava/lang/String;Ljava/lang/Object;)Ljava/lang/Object;";
        private final AndroidEmulator emulator;
        private VM vm;
        private DvmClass bridge;
        private String filesPath, separator, prefix;
        private long signingContext, interceptorContext;
        private boolean unknownCallback;
        private final Map<String, String> preferences = new HashMap<>();

        NativeEngine(Map<String, String> env) throws Exception {
            File apk = file(env, "HG_SIGNER_APK");
            File library = file(env, "HG_SIGNER_LIBRARY");
            byte[] constant = asset(file(env, "HG_SIGNER_S4_CONSTANT"), 4096);
            byte[] prefixConstant = asset(file(env, "HG_SIGNER_PREFIX_CONSTANT"), 4096);
            String license = new String(asset(file(env, "HG_SIGNER_LICENSE"), 65536), StandardCharsets.UTF_8).trim();
            if (license.isEmpty()) throw new IOException();
            Path root = Paths.get(required(env, "HG_SIGNER_STATE_DIR")).toAbsolutePath();
            Files.createDirectories(root);
            emulator = AndroidEmulatorBuilder.for64Bit().setProcessName("com.phoenix.read")
                .setRootDir(root.toFile()).addBackendFactory(new Unicorn2Factory(false)).build();
            try {
                emulator.setTimeout(15000000L);
                emulator.getMemory().setLibraryResolver(new AndroidResolver(23));
                vm = emulator.createDalvikVM(apk);
                vm.setJni(strictJni(this, () -> unknownCallback = true));
                vm.setVerbose(false);
                new AndroidModule(emulator, vm).register(emulator.getMemory());
                vm.resolveClass("com/bytedance/mobsec/metasec/ml/MS",
                    vm.resolveClass("ms/bd/c/q2", vm.resolveClass("ms/bd/c/k3", vm.resolveClass("java/lang/Object"))));
                DalvikModule module = vm.loadLibrary(library, true);
                module.callJNI_OnLoad(emulator);
                bridge = vm.resolveClass("ms/bd/c/k3");
                DvmObject<?> context = vm.resolveClass("android/app/Application",
                    vm.resolveClass("android/content/Context")).newObject(null);
                // This boundary returns null in verified M0; it is not the boolean config-init result.
                call(0x01000003, 0L, null, context);
                Object version = value(call(0x01000001, 0L, "73dd8b", new ByteArray(vm, constant)));
                String directory = (String) value(call(0x01000001, 0L, "afc0d5",
                    new ByteArray(vm, new byte[]{0x3e,0x69,0x03,0x40,0x5a,0x36,0x63})));
                if (!directory.matches("[A-Za-z0-9_.-]+") || directory.equals("..")) throw new IOException();
                filesPath = "/data/user/0/com.phoenix.read/files/" + directory;
                Files.createDirectories(root.resolve(filesPath.substring(1)));
                separator = (String) value(call(0x01000001, 0L, "ed955b", new ByteArray(vm, new byte[]{0x48,0x7a})));
                if (separator.isEmpty()) throw new IOException();
                String config = JSON.writeValueAsString(Arrays.asList("8662", "", "", license, version, "huawei_8662_64",
                    env.getOrDefault("HG_DEVICE_ID", ""), "", env.getOrDefault("HG_INSTALL_ID", ""), "", "0", "-1",
                    "99999", "", "0", Collections.emptyList(), Collections.emptyList()));
                DvmObject<?> configured = call(0x04000001, 0L, config, null);
                requireInitialized(configured == null ? null : configured.getValue(), signingContext, interceptorContext);
                prefix = (String) value(call(0x01000001, 0L, "2a670a", new ByteArray(vm, prefixConstant)));
                if (prefix.isEmpty() || unknownCallback) throw new IOException();
            } catch (Throwable failure) {
                emulator.close();
                throw new IOException("native initialization failed");
            }
        }

        private DvmObject<?> call(int opcode, long context, String text, DvmObject<?> object) {
            DvmObject<?> result = bridge.callStaticJniMethodObject(emulator, CALL, opcode, 0, context, text, object);
            if (unknownCallback) throw new IllegalStateException();
            return result;
        }
        private static Object value(DvmObject<?> object) throws IOException {
            if (object == null || object.getValue() == null) throw new IOException();
            return object.getValue();
        }
        public Map<String, String> sign(String url, Map<String, String> input) throws Exception {
            if (!url.startsWith(prefix)) throw new IOException();
            // DvmClass.callStaticJniMethodObject clears local refs in its finally block.
            DvmObject<?>[] pairs = new DvmObject<?>[input.size() * 2];
            int position = 0;
            for (Map.Entry<String, String> entry : input.entrySet()) {
                pairs[position++] = new StringObject(vm, entry.getKey());
                pairs[position++] = new StringObject(vm, entry.getValue());
            }
            DvmObject<?>[] signed = (DvmObject<?>[]) value(call(0x03000001, signingContext, url, new ArrayObject(pairs)));
            if (signed.length == 0 || signed.length % 2 != 0) throw new IOException();
            Map<String, String> output = new LinkedHashMap<>();
            Set<String> seen = new HashSet<>();
            for (int i = 0; i < signed.length; i += 2) {
                String name = (String) value(signed[i]);
                String val = (String) value(signed[i + 1]);
                if (!seen.add(name.toLowerCase(Locale.ROOT))) throw new IOException();
                output.put(name, val);
            }
            return output;
        }
        public void close() throws Exception { emulator.close(); }

        @Override public DvmObject<?> callObjectMethodV(BaseVM vm, DvmObject<?> object, String signature, VaList args) {
            if (signature.equals("java/lang/Thread->getName()Ljava/lang/String;"))
                return new StringObject(vm, ((Thread) object.getValue()).getName());
            if (signature.equals("java/lang/Thread->getStackTrace()[Ljava/lang/StackTraceElement;")) {
                StackTraceElement[] frames = ((Thread) object.getValue()).getStackTrace();
                DvmObject<?>[] wrapped = new DvmObject<?>[frames.length];
                for (int i = 0; i < frames.length; i++) wrapped[i] = vm.resolveClass("java/lang/StackTraceElement").newObject(frames[i]);
                return new ArrayObject(wrapped);
            }
            if (signature.equals("java/lang/StackTraceElement->getClassName()Ljava/lang/String;"))
                return new StringObject(vm, ((StackTraceElement) object.getValue()).getClassName());
            if (signature.equals("java/lang/StackTraceElement->getMethodName()Ljava/lang/String;"))
                return new StringObject(vm, ((StackTraceElement) object.getValue()).getMethodName());
            return super.callObjectMethodV(vm, object, signature, args);
        }
        @Override public long callLongMethodV(BaseVM vm, DvmObject<?> object, String signature, VaList args) {
            if (signature.equals("java/lang/Long->longValue()J")) return ((Number) object.getValue()).longValue();
            return super.callLongMethodV(vm, object, signature, args);
        }
        @Override public DvmObject<?> callStaticObjectMethodV(BaseVM vm, DvmClass type, String signature, VaList args) {
            if (signature.equals("java/lang/Thread->currentThread()Ljava/lang/Thread;"))
                return vm.resolveClass("java/lang/Thread").newObject(Thread.currentThread());
            if (signature.equals("java/lang/Boolean->valueOf(Z)Ljava/lang/Boolean;"))
                return DvmBoolean.valueOf(vm, args.getIntArg(0) != 0);
            if (signature.equals("com/bytedance/mobsec/metasec/ml/MS->b(IIJLjava/lang/String;Ljava/lang/Object;)Ljava/lang/Object;")) {
                int opcode = args.getIntArg(0);
                switch (opcode) {
                    case 0x1000000e: return DvmLong.valueOf(vm, 2L);
                    case 0x1000000f: return DvmLong.valueOf(vm, 0L);
                    case 0x01000011: return new StringObject(vm, "7.4.3.32");
                    case 0x00010003: if (filesPath != null) return new StringObject(vm, filesPath); break;
                    case 0x01000022: {
                        String key = args.getObjectArg(3).getValue() + ":" + args.getObjectArg(4).getValue();
                        String stored = preferences.get(key);
                        return stored == null ? null : new StringObject(vm, stored);
                    }
                    case 0x01000023: {
                        String[] parts = ((String) args.getObjectArg(3).getValue()).split(Pattern.quote(separator));
                        if (parts.length < 2) throw new IllegalArgumentException();
                        preferences.put(parts[0] + ":" + parts[1], (String) args.getObjectArg(4).getValue());
                        return null;
                    }
                    case 0x01000025: return new StringObject(vm, UUID.randomUUID().toString());
                    case 0x02000001: signingContext = args.getLongArg(2); return DvmBoolean.valueOf(vm, true);
                    case 0x02000002: interceptorContext = args.getLongArg(2); return DvmBoolean.valueOf(vm, true);
                    default: break;
                }
                unknownCallback = true;
                throw new UnsupportedOperationException();
            }
            return super.callStaticObjectMethodV(vm, type, signature, args);
        }
        private static String required(Map<String, String> env, String name) throws IOException {
            String value = env.get(name);
            if (value == null || value.isEmpty()) throw new IOException();
            return value;
        }
        private static File file(Map<String, String> env, String name) throws IOException {
            File file = new File(required(env, name));
            if (!file.isAbsolute() || !file.isFile()) throw new IOException();
            return file;
        }
        private static byte[] asset(File file, int limit) throws IOException {
            try (InputStream input = new FileInputStream(file); ByteArrayOutputStream bytes = new ByteArrayOutputStream()) {
                byte[] chunk = new byte[1024];
                int count;
                while ((count = input.read(chunk)) != -1) {
                    if (bytes.size() + count > limit) throw new IOException();
                    bytes.write(chunk, 0, count);
                }
                if (bytes.size() == 0) throw new IOException();
                return bytes.toByteArray();
            }
        }
    }

    static void requireInitialized(Object result, long signingContext, long interceptorContext) throws IOException {
        if (!Boolean.TRUE.equals(result) || signingContext == 0 || interceptorContext == 0) throw new IOException();
    }

    static Jni strictJni(AbstractJni target, Runnable failureLatch) {
        return (Jni) java.lang.reflect.Proxy.newProxyInstance(Jni.class.getClassLoader(),
            new Class<?>[]{Jni.class}, (proxy, method, args) -> {
                try {
                    // GetMethodID/GetFieldID discovery is metadata, not execution.
                    // M0 delegates these to AbstractJni; actual invocations below
                    // still require an observed signature and latch exceptions.
                    if (method.getName().equals("acceptMethod") || method.getName().equals("acceptField"))
                        return method.invoke(target, args);
                    String signature = null;
                    if (args != null) for (Object arg : args) {
                        if (arg instanceof DvmMethod) signature = ((DvmMethod) arg).getSignature();
                        if (arg instanceof String) signature = (String) arg;
                    }
                    if (!CALLBACKS.contains(signature)) throw new UnsupportedOperationException();
                    return method.invoke(target, args);
                } catch (java.lang.reflect.InvocationTargetException failure) {
                    failureLatch.run();
                    throw failure.getCause();
                } catch (Throwable failure) {
                    failureLatch.run();
                    throw failure;
                }
            });
    }
}
