// Persistent execution observer for pairs of class files.
//
// Protocol (big-endian int32 lengths): each request begins with a 1-byte opcode.
// Opcode 0 (OBSERVE_PAIR) sends framed UTF-8 binary class name, framed reference
// class bytes, and framed candidate class bytes, and returns two observations
// (reference then candidate). The candidate must declare the fields and methods of
// the reference, with the same descriptors and access flags; a static initializer is
// exempt because reflection cannot observe it. Opcode 1 (OBSERVE_CANDIDATE) sends framed name and
// framed candidate class bytes, and returns one observation. Candidate classes
// undergo structural and bytecode verification via java.lang.classfile before
// loading. An observation is int status, stdout evidence, stderr evidence, and
// framed UTF-8 detail. Stream evidence is framed bounded prefix, int64 total
// length, framed SHA-256 digest of the complete stream, and int truncation flag.
import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.FileDescriptor;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PrintStream;
import java.lang.classfile.Attribute;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeElement;
import java.lang.classfile.FieldModel;
import java.lang.classfile.Instruction;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.attribute.CodeAttribute;
import java.lang.classfile.attribute.LineNumberInfo;
import java.lang.classfile.attribute.LineNumberTableAttribute;
import java.lang.classfile.attribute.StackMapFrameInfo;
import java.lang.classfile.attribute.StackMapTableAttribute;
import java.lang.classfile.instruction.BranchInstruction;
import java.lang.classfile.instruction.ExceptionCatch;
import java.lang.classfile.instruction.LookupSwitchInstruction;
import java.lang.classfile.instruction.TableSwitchInstruction;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HashSet;
import java.util.List;
import java.util.Objects;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

public final class Observe {
    private static final int OBSERVE_PAIR = 0;
    private static final int OBSERVE_CANDIDATE = 1;
    private static final int RETURNED = 0;
    private static final int THREW = 1;
    private static final int LOAD_FAILED = 2;
    private static final int TIMED_OUT = 3;
    private static final int NOT_RUN = 4;
    private static final long DEFAULT_TIMEOUT_MS = 5000;
    private static final int READY = 0x4e4a4f42;
    private static final int MAX_OUTPUT_BYTES = 1 << 20;
    private static final int EXPECTED_MAJOR_VERSION = 69;
    private static final int MAX_THROWABLE_DEPTH = 8;
    private static final String OBSERVED_LOADER_NAME = "observed";

    private static final int ACC_PUBLIC = 0x0001;
    private static final int ACC_PRIVATE = 0x0002;
    private static final int ACC_PROTECTED = 0x0004;
    private static final int ACC_STATIC = 0x0008;
    private static final int ACC_VARARGS = 0x0080;
    private static final int ACC_NATIVE = 0x0100;
    private static final int ACC_INTERFACE = 0x0200;
    private static final int ACC_ABSTRACT = 0x0400;
    private static final int ACCESS_FLAGS = ACC_PUBLIC | ACC_PRIVATE | ACC_PROTECTED;

    private static final PrintStream NULL_STREAM =
            new PrintStream(OutputStream.nullOutputStream(), true, StandardCharsets.UTF_8);

    public static void main(String[] args) throws IOException {
        long timeoutMs = parseTimeoutMs(args);
        // Keep the protocol streams attached to the raw descriptors. Observed
        // classes may write to System.out and System.err without corrupting it.
        DataInputStream in = new DataInputStream(
                new BufferedInputStream(new FileInputStream(FileDescriptor.in)));
        DataOutputStream out = new DataOutputStream(
                new BufferedOutputStream(new FileOutputStream(FileDescriptor.out)));
        System.setOut(NULL_STREAM);
        System.setErr(NULL_STREAM);
        System.setIn(InputStream.nullInputStream());
        out.writeInt(READY);
        out.flush();

        while (true) {
            int opcode = in.read();
            if (opcode == -1) {
                return;
            }
            if (opcode == OBSERVE_PAIR) {
                String name = readString(in);
                byte[] referenceBytes = readFrame(in);
                byte[] candidateBytes = readFrame(in);

                Result reference = runOne(name, referenceBytes, timeoutMs);
                Result candidate = reference.status == TIMED_OUT
                        ? Result.notRun()
                        : runCandidate(name, referenceBytes, candidateBytes, timeoutMs);
                reference.writeTo(out);
                candidate.writeTo(out);
                out.flush();

                if (reference.status == TIMED_OUT || candidate.status == TIMED_OUT) {
                    Runtime.getRuntime().halt(124);
                }
            } else if (opcode == OBSERVE_CANDIDATE) {
                String name = readString(in);
                byte[] candidateBytes = readFrame(in);

                Result candidate = runCandidate(name, null, candidateBytes, timeoutMs);
                candidate.writeTo(out);
                out.flush();

                if (candidate.status == TIMED_OUT) {
                    Runtime.getRuntime().halt(124);
                }
            } else {
                throw new IOException("unknown observer request opcode: " + opcode);
            }
        }
    }

    private static long parseTimeoutMs(String[] args) {
        if (args.length == 0) {
            return DEFAULT_TIMEOUT_MS;
        }
        if (args.length == 2 && "--timeout-ms".equals(args[0])) {
            long value;
            try {
                value = Long.parseLong(args[1]);
            } catch (NumberFormatException e) {
                throw new IllegalArgumentException("invalid --timeout-ms value: " + args[1], e);
            }
            if (value <= 0) {
                throw new IllegalArgumentException("--timeout-ms must be positive: " + value);
            }
            return value;
        }
        throw new IllegalArgumentException("usage: Observe [--timeout-ms <positive-ms>]");
    }

    /** Check the candidate before running it. {@code referenceBytes} may be null. */
    private static Result runCandidate(
            String name, byte[] referenceBytes, byte[] candidateBytes, long timeoutMs) {
        String structuralError = validateStructure(candidateBytes);
        if (structuralError == null && referenceBytes != null) {
            structuralError = compareMembers(referenceBytes, candidateBytes);
        }
        if (structuralError != null) {
            return new Result(
                    LOAD_FAILED,
                    StreamEvidence.empty(),
                    StreamEvidence.empty(),
                    "structural: " + structuralError);
        }
        return runOne(name, candidateBytes, timeoutMs);
    }

    private static Result runOne(String name, byte[] classBytes, long timeoutMs) {
        SyncBuffer stdout = new SyncBuffer();
        SyncBuffer stderr = new SyncBuffer();
        PrintStream capturedOut = new PrintStream(stdout, true, StandardCharsets.UTF_8);
        PrintStream capturedErr = new PrintStream(stderr, true, StandardCharsets.UTF_8);
        FutureTask<Outcome> task = new FutureTask<>(() -> invoke(name, classBytes));
        Thread thread = new Thread(task, "observe-class");
        thread.setDaemon(true);

        System.setOut(capturedOut);
        System.setErr(capturedErr);
        thread.start();

        Outcome outcome;
        try {
            outcome = task.get(timeoutMs, TimeUnit.MILLISECONDS);
        } catch (TimeoutException e) {
            task.cancel(true);
            outcome = new Outcome(TIMED_OUT, "");
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            outcome = new Outcome(LOAD_FAILED, throwableDetail(e));
        } catch (ExecutionException e) {
            outcome = new Outcome(LOAD_FAILED, throwableDetail(e.getCause()));
        } finally {
            System.setOut(NULL_STREAM);
            System.setErr(NULL_STREAM);
        }

        return new Result(outcome.status, stdout.snapshot(), stderr.snapshot(), outcome.detail);
    }

    private static Outcome invoke(String name, byte[] classBytes) {
        try {
            ByteClassLoader loader = new ByteClassLoader();
            Thread.currentThread().setContextClassLoader(loader);
            Class<?> type = loader.define(name, classBytes);
            Method main = type.getMethod("main", String[].class);
            try {
                main.invoke(null, (Object) new String[0]);
                return new Outcome(RETURNED, "");
            } catch (InvocationTargetException e) {
                Throwable cause = e.getCause() == null ? e : e.getCause();
                return new Outcome(THREW, throwableDetail(cause));
            } catch (ExceptionInInitializerError | StackOverflowError e) {
                return new Outcome(THREW, throwableDetail(e));
            }
        } catch (Throwable t) {
            return new Outcome(LOAD_FAILED, throwableDetail(t));
        }
    }

    private static String validateStructure(byte[] classBytes) {
        try {
            String rawError = validateRawClassFraming(classBytes);
            if (rawError != null) {
                return rawError;
            }
            ClassFile classFile = ClassFile.of();
            ClassModel model = classFile.parse(classBytes);
            for (MethodModel method : model.methods()) {
                int codeAttributes = 0;
                for (Attribute<?> attr : method.attributes()) {
                    if (attr instanceof CodeAttribute code) {
                        codeAttributes++;
                        if (codeAttributes > 1) {
                            return "method " + method.methodName().stringValue()
                                    + " has multiple Code attributes";
                        }
                        String codeError = validateCode(code);
                        if (codeError != null) {
                            return codeError;
                        }
                    }
                }
            }
            String shapeError = validateClassShape(model);
            if (shapeError != null) {
                return shapeError;
            }
            List<VerifyError> verifyErrors = classFile.verify(model);
            if (!verifyErrors.isEmpty()) {
                return throwableDetail(verifyErrors.getFirst());
            }
            return null;
        } catch (Throwable t) {
            return throwableDetail(t);
        }
    }

    private static String compareMembers(byte[] referenceBytes, byte[] candidateBytes) {
        TreeMap<String, Integer> reference = memberFlags(referenceBytes);
        TreeMap<String, Integer> candidate = memberFlags(candidateBytes);
        TreeSet<String> members = new TreeSet<>(reference.keySet());
        members.addAll(candidate.keySet());
        for (String member : members) {
            Integer expected = reference.get(member);
            Integer actual = candidate.get(member);
            if (!Objects.equals(expected, actual)) {
                return String.format("member mismatch: %s (expected flags=%s, got flags=%s)",
                        member, describeFlags(expected), describeFlags(actual));
            }
        }
        return null;
    }

    private static String describeFlags(Integer flags) {
        return flags == null ? "none" : String.format("0x%04x", flags);
    }

    /** Access flags by kind, name, and descriptor of every member except {@code <clinit>}. */
    private static TreeMap<String, Integer> memberFlags(byte[] classBytes) {
        ClassModel model = ClassFile.of().parse(classBytes);
        TreeMap<String, Integer> flags = new TreeMap<>();
        for (FieldModel field : model.fields()) {
            flags.put(
                    "field " + field.fieldName().stringValue() + " "
                            + field.fieldType().stringValue(),
                    field.flags().flagsMask());
        }
        for (MethodModel method : model.methods()) {
            String name = method.methodName().stringValue();
            if (!"<clinit>".equals(name)) {
                flags.put(
                        "method " + name + method.methodType().stringValue(),
                        method.flags().flagsMask());
            }
        }
        return flags;
    }

    private static String validateClassShape(ClassModel model) {
        int classFlags = model.flags().flagsMask();
        if ((classFlags & ACC_PUBLIC) == 0
                || (classFlags & (ACC_INTERFACE | ACC_ABSTRACT)) != 0) {
            return String.format(
                    "class must be public and concrete (flags=0x%04x)", classFlags);
        }

        Set<String> constructors = new HashSet<>();
        int mainCount = 0;
        int clinitCount = 0;

        for (MethodModel method : model.methods()) {
            String methodName = method.methodName().stringValue();
            String desc = method.methodType().stringValue();
            int flags = method.flags().flagsMask();
            boolean hasCode = method.code().isPresent();

            if ("main".equals(methodName)
                    && desc.startsWith("([Ljava/lang/String;)")
                    && !"([Ljava/lang/String;)V".equals(desc)) {
                return "non-void main method descriptor: " + desc;
            }

            if ("<init>".equals(methodName)) {
                if (!constructors.add(desc)) {
                    return "duplicate <init>" + desc + " constructor";
                }
                if (!desc.endsWith(")V")
                        || (flags & ~ACCESS_FLAGS) != 0
                        || Integer.bitCount(flags) > 1
                        || !hasCode) {
                    return String.format(
                            "invalid <init>%s constructor shape (flags=0x%04x, hasCode=%b)",
                            desc, flags, hasCode);
                }
            } else if ("main".equals(methodName) && "([Ljava/lang/String;)V".equals(desc)) {
                mainCount++;
                if (mainCount > 1) {
                    return "duplicate main([Ljava/lang/String;)V method";
                }
                if ((flags & (ACC_PUBLIC | ACC_STATIC)) != (ACC_PUBLIC | ACC_STATIC)
                        || (flags & (ACC_ABSTRACT | ACC_NATIVE | ACC_VARARGS)) != 0
                        || !hasCode) {
                    return String.format(
                            "invalid main([Ljava/lang/String;)V method shape (flags=0x%04x, hasCode=%b)",
                            flags, hasCode);
                }
            } else if ("<clinit>".equals(methodName)) {
                clinitCount++;
                if (clinitCount > 1) {
                    return "duplicate <clinit> method";
                }
                if (!"()V".equals(desc)
                        || (flags & ACC_STATIC) == 0
                        || (flags & (ACC_ABSTRACT | ACC_NATIVE)) != 0
                        || !hasCode) {
                    return String.format(
                            "invalid <clinit> method shape (desc=%s, flags=0x%04x, hasCode=%b)",
                            desc, flags, hasCode);
                }
            }
        }

        if (constructors.isEmpty()) {
            return "missing <init> constructor";
        }
        if (mainCount == 0) {
            return "missing public static void main(String[]) method";
        }
        return null;
    }

    private static String validateRawClassFraming(byte[] bytes) {
        RawCursor cursor = new RawCursor(bytes);
        int magic = cursor.u4();
        if (magic != 0xCAFEBABE) {
            return String.format("bad class magic 0x%08X", magic);
        }
        int minor = cursor.u2();
        int major = cursor.u2();
        if (major != EXPECTED_MAJOR_VERSION) {
            return "expected major version " + EXPECTED_MAJOR_VERSION + ", got " + major;
        }
        if (minor != 0) {
            return "expected minor version 0, got " + minor;
        }
        int cpCount = cursor.u2();
        if (cpCount < 1) {
            return "constant_pool_count must be nonzero";
        }
        int index = 1;
        while (index < cpCount) {
            int tag = cursor.u1();
            switch (tag) {
                case 1 -> cursor.skip(cursor.u2());
                case 3, 4, 9, 10, 11, 12, 17, 18 -> cursor.skip(4);
                case 5, 6 -> {
                    cursor.skip(8);
                    if (index + 1 >= cpCount) {
                        return "two-slot constant at index " + index + " has no phantom slot";
                    }
                    index++;
                }
                case 7, 8, 16, 19, 20 -> cursor.skip(2);
                case 15 -> cursor.skip(3);
                default -> {
                    return "unknown constant-pool tag " + tag + " at index " + index;
                }
            }
            index++;
        }
        cursor.skip(6); // access_flags, this_class, super_class
        int interfacesCount = cursor.u2();
        cursor.skip(interfacesCount * 2);
        skipMembers(cursor); // fields
        skipMembers(cursor); // methods
        skipAttributes(cursor); // class attributes
        if (cursor.pos != bytes.length) {
            return "trailing bytes at offset " + cursor.pos;
        }
        return null;
    }

    private static void skipMembers(RawCursor cursor) {
        int count = cursor.u2();
        for (int i = 0; i < count; i++) {
            cursor.skip(6); // access_flags, name_index, descriptor_index
            skipAttributes(cursor);
        }
    }

    private static void skipAttributes(RawCursor cursor) {
        int count = cursor.u2();
        for (int i = 0; i < count; i++) {
            cursor.skip(2); // attribute_name_index
            long length = Integer.toUnsignedLong(cursor.u4());
            if (length > cursor.remaining()) {
                throw new IllegalArgumentException("truncated attribute payload at offset " + cursor.pos);
            }
            cursor.skip((int) length);
        }
    }

    private static String validateCode(CodeAttribute code) {
        int codeLength = code.codeLength();
        if (codeLength <= 0 || codeLength >= 65536) {
            return "invalid code_length " + codeLength;
        }
        byte[] codeBytes = code.codeArray();
        List<CodeElement> elements = code.elementList();
        boolean[] validPc = new boolean[codeLength];
        int[] elementPc = new int[elements.size()];
        int pc = 0;
        for (int i = 0; i < elements.size(); i++) {
            CodeElement element = elements.get(i);
            elementPc[i] = pc;
            if (element instanceof Instruction insn) {
                if (pc < 0 || pc >= codeLength) {
                    return "instruction overflow past code_length " + codeLength;
                }
                validPc[pc] = true;
                pc += insn.sizeInBytes();
            }
        }
        if (pc != codeLength) {
            return "decoded instruction bytes " + pc + " != code_length " + codeLength;
        }

        for (int i = 0; i < elements.size(); i++) {
            CodeElement element = elements.get(i);
            if (element instanceof BranchInstruction branch) {
                String error = checkTargetPc(code, branch.target(), validPc, "branch target");
                if (error != null) {
                    return error;
                }
            } else if (element instanceof TableSwitchInstruction sw) {
                // Validate raw tableswitch bytes directly: JDK 25's
                // BoundTableSwitchInstruction.cases() overflows signed int when
                // high == Integer.MAX_VALUE, and direct checks also enforce zero padding.
                String error = checkTableSwitch(codeBytes, elementPc[i], sw.sizeInBytes(), validPc);
                if (error != null) {
                    return error;
                }
            } else if (element instanceof LookupSwitchInstruction sw) {
                String error = checkLookupSwitch(codeBytes, elementPc[i], sw.sizeInBytes(), validPc);
                if (error != null) {
                    return error;
                }
            } else if (element instanceof ExceptionCatch ec) {
                String error = checkTargetPc(code, ec.tryStart(), validPc, "exception tryStart");
                if (error != null) {
                    return error;
                }
                int endPc = code.labelToBci(ec.tryEnd());
                if (endPc < 0 || (endPc != codeLength && (endPc >= codeLength || !validPc[endPc]))) {
                    return "exception tryEnd " + endPc + " is not a valid instruction boundary";
                }
                error = checkTargetPc(code, ec.handler(), validPc, "exception handler");
                if (error != null) {
                    return error;
                }
            }
        }

        for (Attribute<?> attr : code.attributes()) {
            if (attr instanceof LineNumberTableAttribute lnt) {
                for (LineNumberInfo line : lnt.lineNumbers()) {
                    int startPc = line.startPc();
                    if (startPc < 0 || startPc >= codeLength || !validPc[startPc]) {
                        return "LineNumberTable start_pc " + startPc
                                + " is not an instruction boundary";
                    }
                }
            } else if (attr instanceof StackMapTableAttribute smt) {
                for (StackMapFrameInfo frame : smt.entries()) {
                    String error = checkTargetPc(code, frame.target(), validPc, "StackMapTable frame");
                    if (error != null) {
                        return error;
                    }
                    // Force decoding of all verification_type_info entries.
                    frame.locals().size();
                    frame.stack().size();
                }
            }
        }
        return null;
    }

    private static String checkSwitchHeader(
            byte[] codeBytes,
            int insnPc,
            int sizeInBytes,
            int expectedOpcode,
            int fixedBytes,
            boolean[] validPc,
            String kind) {
        int endPc = insnPc + sizeInBytes;
        if (insnPc < 0 || endPc > codeBytes.length || (codeBytes[insnPc] & 0xff) != expectedOpcode) {
            return "invalid " + kind + " framing at pc " + insnPc;
        }
        int pad = 3 - (insnPc & 3);
        int payload = insnPc + 1 + pad;
        if (payload + fixedBytes > endPc) {
            return "truncated " + kind + " header at pc " + insnPc;
        }
        for (int p = insnPc + 1; p < payload; p++) {
            if (codeBytes[p] != 0) {
                return "non-zero " + kind + " pad byte at pc " + insnPc;
            }
        }
        int defaultOff = readIntBe(codeBytes, payload);
        return checkRawTargetPc(insnPc, defaultOff, validPc, kind + " default");
    }

    private static String checkTableSwitch(
            byte[] codeBytes, int insnPc, int sizeInBytes, boolean[] validPc) {
        String error =
                checkSwitchHeader(codeBytes, insnPc, sizeInBytes, 0xaa, 12, validPc, "tableswitch");
        if (error != null) {
            return error;
        }
        int endPc = insnPc + sizeInBytes;
        int payload = insnPc + 1 + (3 - (insnPc & 3));
        int low = readIntBe(codeBytes, payload + 4);
        int high = readIntBe(codeBytes, payload + 8);
        if (low > high) {
            return "tableswitch low " + low + " > high " + high + " at pc " + insnPc;
        }
        long count = (long) high - (long) low + 1L;
        if (payload + 12L + count * 4L != endPc) {
            return "tableswitch length mismatch at pc " + insnPc;
        }
        for (long idx = 0; idx < count; idx++) {
            int offset = readIntBe(codeBytes, payload + 12 + (int) (idx * 4L));
            error = checkRawTargetPc(insnPc, offset, validPc, "tableswitch case");
            if (error != null) {
                return error;
            }
        }
        return null;
    }

    private static String checkLookupSwitch(
            byte[] codeBytes, int insnPc, int sizeInBytes, boolean[] validPc) {
        String error =
                checkSwitchHeader(codeBytes, insnPc, sizeInBytes, 0xab, 8, validPc, "lookupswitch");
        if (error != null) {
            return error;
        }
        int endPc = insnPc + sizeInBytes;
        int payload = insnPc + 1 + (3 - (insnPc & 3));
        int npairs = readIntBe(codeBytes, payload + 4);
        if (npairs < 0 || payload + 8L + (long) npairs * 8L != endPc) {
            return "lookupswitch length mismatch at pc " + insnPc;
        }
        int prevKey = 0;
        for (int idx = 0; idx < npairs; idx++) {
            int entryPos = payload + 8 + idx * 8;
            int key = readIntBe(codeBytes, entryPos);
            if (idx > 0 && key <= prevKey) {
                return "lookupswitch keys not strictly ascending at pc " + insnPc;
            }
            prevKey = key;
            int offset = readIntBe(codeBytes, entryPos + 4);
            error = checkRawTargetPc(insnPc, offset, validPc, "lookupswitch case");
            if (error != null) {
                return error;
            }
        }
        return null;
    }

    private static int readIntBe(byte[] bytes, int offset) {
        return ((bytes[offset] & 0xff) << 24)
                | ((bytes[offset + 1] & 0xff) << 16)
                | ((bytes[offset + 2] & 0xff) << 8)
                | (bytes[offset + 3] & 0xff);
    }

    private static String checkRawTargetPc(
            int insnPc, int offset, boolean[] validPc, String kind) {
        long bci = (long) insnPc + (long) offset;
        if (bci < 0 || bci >= validPc.length || !validPc[(int) bci]) {
            return kind + " " + bci + " is not an instruction boundary";
        }
        return null;
    }

    private static String checkTargetPc(
            CodeAttribute code, Label label, boolean[] validPc, String kind) {
        int bci = code.labelToBci(label);
        if (bci < 0 || bci >= validPc.length || !validPc[bci]) {
            return kind + " " + bci + " is not an instruction boundary";
        }
        return null;
    }

    private static final class RawCursor {
        private final byte[] bytes;
        private int pos;

        RawCursor(byte[] bytes) {
            this.bytes = bytes;
        }

        int remaining() {
            return bytes.length - pos;
        }

        int u1() {
            if (remaining() < 1) {
                throw new IllegalArgumentException("unexpected EOF at offset " + pos);
            }
            return bytes[pos++] & 0xff;
        }

        int u2() {
            if (remaining() < 2) {
                throw new IllegalArgumentException("unexpected EOF at offset " + pos);
            }
            int value = ((bytes[pos] & 0xff) << 8) | (bytes[pos + 1] & 0xff);
            pos += 2;
            return value;
        }

        int u4() {
            if (remaining() < 4) {
                throw new IllegalArgumentException("unexpected EOF at offset " + pos);
            }
            int value = ((bytes[pos] & 0xff) << 24)
                    | ((bytes[pos + 1] & 0xff) << 16)
                    | ((bytes[pos + 2] & 0xff) << 8)
                    | (bytes[pos + 3] & 0xff);
            pos += 4;
            return value;
        }

        void skip(int length) {
            if (length < 0 || length > remaining()) {
                throw new IllegalArgumentException("unexpected EOF at offset " + pos);
            }
            pos += length;
        }
    }

    private static String throwableDetail(Throwable t) {
        return throwableDetail(t, 0);
    }

    private static String throwableDetail(Throwable t, int depth) {
        if (t == null) {
            return "java.lang.Throwable";
        }
        if (t instanceof ExceptionInInitializerError && depth < MAX_THROWABLE_DEPTH) {
            Throwable cause = t.getCause();
            if (cause != null) {
                return t.getClass().getName() + ": " + throwableDetail(cause, depth + 1);
            }
        }
        StringBuilder detail = new StringBuilder(t.getClass().getName());
        String message = t.getMessage();
        if (message != null && !message.isEmpty()) {
            detail.append(": ").append(message);
        }
        appendObservedFrames(detail, t);
        return detail.toString();
    }

    /**
     * Append {@code method:line} for each frame of the observed class, innermost first. A
     * {@link VirtualMachineError} gets none: the depth of a stack overflow varies between runs, and
     * the JVM records traces only for the first few {@link OutOfMemoryError}s of a process.
     */
    private static void appendObservedFrames(StringBuilder detail, Throwable t) {
        if (t instanceof VirtualMachineError) {
            return;
        }
        for (StackTraceElement frame : t.getStackTrace()) {
            if (OBSERVED_LOADER_NAME.equals(frame.getClassLoaderName())) {
                detail.append('\n')
                        .append(frame.getMethodName())
                        .append(':')
                        .append(frame.getLineNumber());
            }
        }
    }

    private static String readString(DataInputStream in) throws IOException {
        return new String(readFrame(in), StandardCharsets.UTF_8);
    }

    private static byte[] readFrame(DataInputStream in) throws IOException {
        int length = in.readInt();
        if (length < 0) {
            throw new IOException("negative frame length");
        }
        byte[] bytes = new byte[length];
        in.readFully(bytes);
        return bytes;
    }

    private static void writeFrame(DataOutputStream out, byte[] bytes) throws IOException {
        out.writeInt(bytes.length);
        out.write(bytes);
    }

    private static final class ByteClassLoader extends ClassLoader {
        ByteClassLoader() {
            super(OBSERVED_LOADER_NAME, ClassLoader.getPlatformClassLoader());
        }

        Class<?> define(String name, byte[] bytes) {
            return defineClass(name, bytes, 0, bytes.length);
        }
    }

    private record Outcome(int status, String detail) {}

    private record Result(int status, StreamEvidence stdout, StreamEvidence stderr, String detail) {
        static Result notRun() {
            return new Result(NOT_RUN, StreamEvidence.empty(), StreamEvidence.empty(), "");
        }

        void writeTo(DataOutputStream out) throws IOException {
            out.writeInt(status);
            stdout.writeTo(out);
            stderr.writeTo(out);
            writeFrame(out, detail.getBytes(StandardCharsets.UTF_8));
        }
    }

    private record StreamEvidence(byte[] prefix, long totalLength, byte[] sha256, boolean truncated) {
        static StreamEvidence empty() {
            return new StreamEvidence(new byte[0], 0, newDigest().digest(), false);
        }

        void writeTo(DataOutputStream out) throws IOException {
            writeFrame(out, prefix);
            out.writeLong(totalLength);
            writeFrame(out, sha256);
            out.writeInt(truncated ? 1 : 0);
        }
    }

    private static final class SyncBuffer extends OutputStream {
        private final ByteArrayOutputStream prefix = new ByteArrayOutputStream();
        private final MessageDigest digest = newDigest();
        private long totalLength;

        @Override
        public synchronized void write(int value) {
            digest.update((byte) value);
            totalLength = Math.addExact(totalLength, 1);
            if (prefix.size() < MAX_OUTPUT_BYTES) {
                prefix.write(value);
            }
        }

        @Override
        public synchronized void write(byte[] bytes, int offset, int length) {
            if (offset < 0 || length < 0 || offset > bytes.length - length) {
                throw new IndexOutOfBoundsException();
            }
            digest.update(bytes, offset, length);
            totalLength = Math.addExact(totalLength, length);
            int remaining = MAX_OUTPUT_BYTES - prefix.size();
            if (remaining > 0) {
                prefix.write(bytes, offset, Math.min(length, remaining));
            }
        }

        synchronized StreamEvidence snapshot() {
            byte[] captured = prefix.toByteArray();
            return new StreamEvidence(
                    captured,
                    totalLength,
                    digest.digest(),
                    totalLength > captured.length);
        }
    }

    private static MessageDigest newDigest() {
        try {
            return MessageDigest.getInstance("SHA-256");
        } catch (NoSuchAlgorithmException e) {
            throw new ExceptionInInitializerError(e);
        }
    }
}
