// Persistent in-memory javac worker for the differential fuzzer.
//
// WHY THIS EXISTS. The fuzzer's wall time was dominated by re-spawning `javac`:
// each spawn pays ~0.3s JVM launch AND — the bigger cost — javac re-JIT-warming
// its whole front-end from cold, a cost that only exists once per JVM lifetime.
// Batching amortized the LAUNCH but not the re-warm. This worker keeps ONE JVM
// hot for the entire run: sources arrive over stdin and generated `.class` bytes
// leave over stdout. Source and output classes stay in memory; the standard file
// manager can still read the platform class path.
//
// BYTE-IDENTITY IS THE WHOLE POINT, so this must produce the EXACT bytes the
// `javac` CLI (`javac -d <dir> Name.java`) produces, or it is worthless as the
// fuzzer's oracle. The fuzzer's `--verify-worker` mode checks a generated sample:
// it compares worker acceptance and bytes with real configured CLI invocations and
// must be rerun after every JDK or worker change. Two inputs are kept aligned:
//   1. Compiler options. We pass no options, matching the CLI invocation used by
//      the verification gate.
//   2. Source-file name. The `.class` couples to the source name via the
//      SourceFile attribute (and LineNumberTable). The in-memory source is named
//      "<Class>.java" (URI string:///<Class>.java, getName() "<Class>.java"), so
//      javac's simple-name derivation yields "<Class>.java" — identical to a real
//      file the CLI would open.
//
// ISOLATION. A fresh compilation task is created per request. The JVM and
// StandardJavaFileManager are reused for speed, so empirical CLI equivalence is a
// required gate rather than an assumption about implementation internals.
//
// BATCHING. Each request is one caller-selected javac task. The Rust parent
// partitions an outer generated batch into maximal acceptance-expected runs and
// singleton rejection-expected tasks. The reply retains the task result and every
// class produced before that result. A caught RuntimeException is infrastructure,
// never rejection.
//
// PROTOCOL (big-endian, DataInput/DataOutputStream on both ends; lock-step
// request→response). Request:  int nUnits, then per unit { int nameLen, name utf8,
// int srcLen, src utf8 }. Response: int status (0 rejected, 1 accepted, 2 caught
// RuntimeException), an error-detail string only for status 2, then int nClasses
// and per class { int nameLen, binary-class-name utf8, int len, class bytes }.
// Counts and frames are bounded on both sides.
import java.io.*;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.*;
import javax.tools.*;

public final class FuzzJavac {
    private static final int MAX_UNITS = 100_000;
    private static final int MAX_CLASSES = 100_000;
    private static final int MAX_FRAME_BYTES = 16 * 1024 * 1024;
    private static final int MAX_DETAIL_CHARS = 1_024;

    public static void main(String[] args) throws IOException {
        JavaCompiler comp = ToolProvider.getSystemJavaCompiler();
        if (comp == null) { System.err.println("FuzzJavac: no system java compiler"); System.exit(2); }
        StandardJavaFileManager std = comp.getStandardFileManager(null, null, StandardCharsets.UTF_8);

        // Bind the protocol to the raw stdin/stdout FDs, THEN muzzle System.out/err
        // so a stray println from anywhere can never corrupt the binary stream.
        DataInputStream in = new DataInputStream(new BufferedInputStream(new FileInputStream(FileDescriptor.in)));
        DataOutputStream out = new DataOutputStream(new BufferedOutputStream(new FileOutputStream(FileDescriptor.out)));
        System.setOut(new PrintStream(OutputStream.nullOutputStream()));
        System.setErr(new PrintStream(OutputStream.nullOutputStream()));

        while (true) {
            int nUnits;
            try {
                nUnits = in.readInt();
            } catch (EOFException eof) {
                break; // parent closed stdin -> clean shutdown
            }
            if (nUnits < 0 || nUnits > MAX_UNITS) {
                throw new IOException("invalid source-unit count: " + nUnits);
            }
            List<JavaFileObject> units = new ArrayList<>(nUnits);
            for (int i = 0; i < nUnits; i++) {
                String name = readStr(in);
                String src = readStr(in);
                units.add(new MemSource(name, src));
            }

            MemFileManager fm = new MemFileManager(std);
            int status;
            String detail = null;
            try {
                // null Writer (compiler chatter), no-op diagnostic sink, NO options
                // (match the CLI defaults), no extra classes. One protocol request
                // is one caller-selected javac task; the response contains whatever
                // classes that task emitted.
                Boolean success = comp.getTask(null, fm, d -> {}, null, null, units).call();
                status = Boolean.TRUE.equals(success) ? 1 : 0;
            } catch (RuntimeException e) {
                status = 2;
                detail = boundedDetail(e);
            }

            Map<String, byte[]> classes = fm.outputs();
            Map<String, byte[]> sendClasses = new LinkedHashMap<>();
            for (Map.Entry<String, byte[]> entry : classes.entrySet()) {
                if (sendClasses.size() == MAX_CLASSES) {
                    status = 2;
                    detail = "worker emitted too many classes: " + classes.size();
                    break;
                }
                if (entry.getValue().length > MAX_FRAME_BYTES) {
                    status = 2;
                    detail = "worker emitted oversized class " + entry.getKey()
                            + ": " + entry.getValue().length + " bytes";
                    continue;
                }
                sendClasses.put(entry.getKey(), entry.getValue());
            }
            if (classes.size() > MAX_CLASSES) {
                status = 2;
                detail = "worker emitted too many classes: " + classes.size();
            }
            out.writeInt(status);
            if (status == 2) {
                writeStr(out, detail == null ? "caught RuntimeException" : detail);
            }
            out.writeInt(sendClasses.size());
            for (Map.Entry<String, byte[]> e : sendClasses.entrySet()) {
                writeStr(out, e.getKey());
                out.writeInt(e.getValue().length);
                out.write(e.getValue());
            }
            out.flush();
        }
    }

    private static String readStr(DataInputStream in) throws IOException {
        int len = in.readInt();
        if (len < 0 || len > MAX_FRAME_BYTES) {
            throw new IOException("invalid frame length: " + len);
        }
        byte[] b = new byte[len];
        in.readFully(b);
        return new String(b, StandardCharsets.UTF_8);
    }

    private static void writeStr(DataOutputStream out, String s) throws IOException {
        byte[] b = s.getBytes(StandardCharsets.UTF_8);
        if (b.length > MAX_FRAME_BYTES) {
            throw new IOException("outbound frame too large: " + b.length);
        }
        out.writeInt(b.length);
        out.write(b);
    }

    private static String boundedDetail(RuntimeException e) {
        String detail = e.getClass().getName();
        if (e.getMessage() != null && !e.getMessage().isEmpty()) {
            detail += ": " + e.getMessage();
        }
        detail = detail.replace('\r', ' ').replace('\n', ' ');
        return detail.length() <= MAX_DETAIL_CHARS
                ? detail
                : detail.substring(0, MAX_DETAIL_CHARS);
    }

    /// An in-memory source unit named "<Class>.java" so javac derives the exact
    /// SourceFile attribute a real file would (see the byte-identity note above).
    private static final class MemSource extends SimpleJavaFileObject {
        private final String code;
        private final String fileName;
        MemSource(String className, String code) {
            super(URI.create("string:///" + className + ".java"), Kind.SOURCE);
            this.fileName = className + ".java";
            this.code = code;
        }
        @Override public CharSequence getCharContent(boolean ignoreEncodingErrors) { return code; }
        @Override public String getName() { return fileName; }
    }

    /// Captures every emitted class into a byte buffer instead of a `-d` directory.
    /// Overriding getJavaFileForOutput fully (not delegating) means no output
    /// location need be configured and nothing is written to disk. LinkedHashMap
    /// keeps emission order stable for reproducible responses.
    private static final class MemFileManager
            extends ForwardingJavaFileManager<StandardJavaFileManager> {
        private final Map<String, ByteArrayOutputStream> out = new LinkedHashMap<>();
        MemFileManager(StandardJavaFileManager delegate) { super(delegate); }

        @Override
        public JavaFileObject getJavaFileForOutput(Location location, String className,
                                                   JavaFileObject.Kind kind, FileObject sibling) {
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            out.put(className, bos);
            URI uri = URI.create("mem:///" + className.replace('.', '/') + kind.extension);
            return new SimpleJavaFileObject(uri, kind) {
                @Override public OutputStream openOutputStream() { return bos; }
            };
        }

        Map<String, byte[]> outputs() {
            Map<String, byte[]> m = new LinkedHashMap<>();
            for (Map.Entry<String, ByteArrayOutputStream> e : out.entrySet()) {
                m.put(e.getKey(), e.getValue().toByteArray());
            }
            return m;
        }
    }
}
