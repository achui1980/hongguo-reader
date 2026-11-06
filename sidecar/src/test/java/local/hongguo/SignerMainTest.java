package local.hongguo;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.atomic.AtomicInteger;
import org.junit.jupiter.api.Test;
import static org.junit.jupiter.api.Assertions.*;

class SignerMainTest {
    private static final ObjectMapper JSON = new ObjectMapper();
    private static String request(String id) {
        return "{\"id\":\"" + id + "\",\"url\":\"https://example.invalid/a?x=%2f&x=2+3\",\"headers\":{\"X-Test\":\"sensitive-marker\"}}\n";
    }

    @Test void nativeInitializationRequiresActualTrueAndBothContexts() throws Exception {
        for (Object value : Arrays.asList(null, Boolean.FALSE, "true", Integer.valueOf(1))) {
            assertThrows(IOException.class, () -> SignerMain.requireInitialized(value, 1, 2));
        }
        assertThrows(IOException.class, () -> SignerMain.requireInitialized(Boolean.TRUE, 0, 2));
        assertThrows(IOException.class, () -> SignerMain.requireInitialized(Boolean.TRUE, 1, 0));
        SignerMain.requireInitialized(Boolean.TRUE, 1, 2);
    }

    @Test void methodDiscoveryIsNotAnInvocationButUnknownInvocationsStillFail() {
        AtomicInteger failures = new AtomicInteger();
        com.github.unidbg.linux.android.dvm.Jni jni = SignerMain.strictJni(
            new com.github.unidbg.linux.android.dvm.AbstractJni() {}, failures::incrementAndGet);
        assertTrue(jni.acceptMethod(null, "com/bytedance/mobsec/metasec/ml/MS->a()V", true));
        assertTrue(jni.acceptField(null, "unknown/Type->field:I", false));
        assertEquals(0, failures.get());
        assertThrows(UnsupportedOperationException.class,
            () -> jni.callStaticVoidMethod(null, null, "unknown/Type->method()V", null));
        assertEquals(1, failures.get());
    }

    @Test void missingRuntimeConfigExitsWithOnlyCorrelatedSanitizedError() throws Exception {
        ProcessBuilder builder = new ProcessBuilder(System.getProperty("java.home") + "/bin/java", "-cp",
            System.getProperty("java.class.path"), SignerMain.class.getName());
        builder.environment().keySet().removeIf(key -> key.startsWith("HG_SIGNER_"));
        Process process = builder.start();
        try {
            process.getOutputStream().write(request("a").getBytes(StandardCharsets.UTF_8));
            process.getOutputStream().close();
            assertTrue(process.waitFor(10, java.util.concurrent.TimeUnit.SECONDS), "startup hung");
            assertEquals(1, process.exitValue());
            String stdout = new String(readAll(process.getInputStream()), StandardCharsets.UTF_8);
            String stderr = new String(readAll(process.getErrorStream()), StandardCharsets.UTF_8);
            JsonNode response = JSON.readTree(stdout);
            assertEquals("a", response.get("id").asText());
            assertEquals("init", response.get("error").get("kind").asText());
            assertEquals("signer: stopped after failure\n", stderr);
            assertFalse(stdout.contains("sensitive-marker"));
        } finally { process.destroyForcibly(); }
    }

    private static byte[] readAll(InputStream input) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        byte[] chunk = new byte[1024];
        int count;
        while ((count = input.read(chunk)) != -1) bytes.write(chunk, 0, count);
        return bytes.toByteArray();
    }

    @Test void initializesOnceAndSignsExactMultipleRequestsAndCloses() throws Exception {
        AtomicInteger initialized = new AtomicInteger(), calls = new AtomicInteger(), closed = new AtomicInteger();
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        int status = SignerMain.serve(new ByteArrayInputStream((request("a") + request("b")).getBytes(StandardCharsets.UTF_8)), output, () -> {
            initialized.incrementAndGet();
            return new SignerMain.Engine() {
                public Map<String, String> sign(String url, Map<String, String> headers) {
                    assertTrue("https://example.invalid/a?x=%2f&x=2+3".equals(url), "URL mutated");
                    assertTrue(headers.size() == 1 && "sensitive-marker".equals(headers.get("X-Test")), "headers mutated");
                    calls.incrementAndGet();
                    return Collections.singletonMap("X-Native", "native-result");
                }
                public void close() { closed.incrementAndGet(); }
            };
        }, 4096);
        assertEquals(0, status);
        assertEquals(1, initialized.get());
        assertEquals(2, calls.get());
        assertEquals(1, closed.get());
        String[] lines = output.toString("UTF-8").split("\n");
        assertEquals(2, lines.length);
        for (int i = 0; i < 2; i++) {
            JsonNode response = JSON.readTree(lines[i]);
            assertEquals(i == 0 ? "a" : "b", response.get("id").asText());
            assertTrue("native-result".equals(response.get("headers").get("X-Native").asText()), "native output changed");
            assertEquals(2, response.size());
        }
    }

    @Test void initFailureIsCorrelatedSanitizedAndTerminates() throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        int code = SignerMain.serve(new ByteArrayInputStream((request("a") + request("b")).getBytes(StandardCharsets.UTF_8)), out,
            () -> { throw new IllegalStateException("sensitive-marker"); }, 4096);
        assertEquals(1, code);
        JsonNode response = JSON.readTree(out.toByteArray());
        assertEquals("a", response.get("id").asText());
        assertEquals("init", response.get("error").get("kind").asText());
        assertFalse(out.toString("UTF-8").contains("sensitive-marker"));
    }

    @Test void malformedDuplicateAndOversizedInputNeverInitialize() throws Exception {
        for (String line : Arrays.asList("not-json\n", request("a").replace("\"headers\":", "\"id\":\"duplicate\",\"headers\":"),
                request("a").replace("\"X-Test\":", "\"x-test\":\"duplicate\",\"X-Test\":"),
                String.join("", Collections.nCopies(5000, "x")) + "\n", request("a").trim())) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            int code = SignerMain.serve(new ByteArrayInputStream(line.getBytes(StandardCharsets.UTF_8)), out,
                () -> { fail("invalid input initialized native engine"); return null; }, 4096);
            assertEquals(1, code);
            assertFalse(out.toString("UTF-8").contains("sensitive-marker"));
        }
    }

    @Test void signFailureDoesNotReturnEmptySuccessAndClosesEngine() throws Exception {
        AtomicInteger closed = new AtomicInteger();
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        int code = SignerMain.serve(new ByteArrayInputStream(request("a").getBytes(StandardCharsets.UTF_8)), out, () -> new SignerMain.Engine() {
            public Map<String, String> sign(String url, Map<String, String> headers) { throw new IllegalStateException("sensitive-marker"); }
            public void close() { closed.incrementAndGet(); }
        }, 4096);
        assertEquals(1, code);
        JsonNode response = JSON.readTree(out.toByteArray());
        assertEquals("sign", response.get("error").get("kind").asText());
        assertFalse(response.has("headers"));
        assertFalse(out.toString("UTF-8").contains("sensitive-marker"));
        assertEquals(1, closed.get());
    }
}
