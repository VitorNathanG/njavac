// Persistent execution observer for pairs of class sets, and reference compiler.
//
// Protocol (big-endian int32 lengths): each request begins with a 1-byte opcode. A
// class set is an int count followed by a framed UTF-8 binary name and framed bytes
// for each class. Opcode 0 (OBSERVE_PAIR) sends the framed entry class name, the
// reference set, and the candidate set, and returns two observations (reference then
// candidate). Opcode 1 (OBSERVE_CANDIDATE) sends the same, with an empty reference set
// if there is none, and returns only the observation of the candidate. After one with
// the status TIMED_OUT or EXITED the JVM ends, so none follows it. Opcode 2 (COMPILE)
// sends the framed directory of the class path, which is empty if there is none, and an
// int count and framed source paths. It returns int 1 and a class set, or int 0, framed
// UTF-8 diagnostics, and the framed file name and int line of the first error. A first
// error without a position has an empty name and line 0, and a crash of the compiler an
// empty name and line -1.
//
// The candidate must have the classes of the reference, with the same access flags,
// supertypes, fields, methods with their exceptions and the flags of their parameters,
// generic types of all these, member classes, and nest; a static initializer is exempt
// because reflection cannot observe it. If the reference keeps the assertion status of an
// interface in a class of its own, the candidate must keep it in a field of the interface
// instead. The numbers in the names of anonymous classes can differ: in the comparison and in
// the description of an exception, a class of the candidate has the name of the corresponding
// one of the reference.
// Candidate classes undergo structural and bytecode verification via java.lang.classfile before
// loading. An observation is int status, stdout evidence, stderr evidence, and framed
// UTF-8 detail. Stream evidence is framed bounded prefix, int64 total length, framed
// SHA-256 digest of the complete stream, and int truncation flag.

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayInputStream;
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
import java.io.StringWriter;
import java.io.UncheckedIOException;
import java.lang.classfile.Attribute;
import java.lang.classfile.AttributedElement;
import java.lang.classfile.Attributes;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeElement;
import java.lang.classfile.FieldModel;
import java.lang.classfile.Instruction;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.attribute.CodeAttribute;
import java.lang.classfile.attribute.InnerClassInfo;
import java.lang.classfile.attribute.LineNumberInfo;
import java.lang.classfile.attribute.LineNumberTableAttribute;
import java.lang.classfile.attribute.StackMapFrameInfo;
import java.lang.classfile.attribute.StackMapTableAttribute;
import java.lang.classfile.constantpool.ClassEntry;
import java.lang.classfile.constantpool.FieldRefEntry;
import java.lang.classfile.constantpool.MethodRefEntry;
import java.lang.classfile.constantpool.PoolEntry;
import java.lang.classfile.instruction.BranchInstruction;
import java.lang.classfile.instruction.ExceptionCatch;
import java.lang.classfile.instruction.LookupSwitchInstruction;
import java.lang.classfile.instruction.TableSwitchInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Comparator;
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
import java.util.concurrent.atomic.AtomicReference;
import java.util.concurrent.locks.LockSupport;
import java.util.function.Function;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.stream.Collectors;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.FileObject;
import javax.tools.ForwardingJavaFileManager;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.SimpleJavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.StandardLocation;
import javax.tools.ToolProvider;

public final class Observe {
    private static final int OBSERVE_PAIR = 0;
    private static final int OBSERVE_CANDIDATE = 1;
    private static final int COMPILE = 2;
    private static final int RETURNED = 0;
    private static final int THREW = 1;
    private static final int LOAD_FAILED = 2;
    private static final int TIMED_OUT = 3;
    private static final int EXITED = 4;
    private static final long DEFAULT_TIMEOUT_MS = 5000;
    /** In place of the line of an error. */
    private static final int CRASHED = -1;
    private static final int READY = 0x4e4a4f42;
    private static final int MAX_OUTPUT_BYTES = 1 << 20;
    private static final int EXPECTED_MAJOR_VERSION = 69;
    private static final int MAX_THROWABLE_DEPTH = 8;
    private static final String OBSERVED_LOADER_NAME = "observed";

    private static final int ACC_PUBLIC = 0x0001;
    private static final int ACC_PRIVATE = 0x0002;
    private static final int ACC_PROTECTED = 0x0004;
    private static final int ACC_STATIC = 0x0008;
    private static final int ACC_FINAL = 0x0010;
    private static final int ACC_SUPER = 0x0020;
    private static final int ACC_BRIDGE = 0x0040;
    private static final int ACC_VARARGS = 0x0080;
    private static final int ACC_NATIVE = 0x0100;
    private static final int ACC_INTERFACE = 0x0200;
    private static final int ACC_ABSTRACT = 0x0400;
    private static final int ACC_SYNTHETIC = 0x1000;
    private static final int ACC_MANDATED = 0x8000;
    /** The order of class names in which a class comes before those inside it. */
    private static final Comparator<String> OUTER_FIRST =
            Comparator.comparingInt(String::length).thenComparing(Comparator.naturalOrder());
    private static final Pattern CLASS_TYPE = Pattern.compile("L([^;]+);");
    private static final Pattern CLASS_IN_SIGNATURE = Pattern.compile("L([^;<.]+)");
    private static final Pattern ERASED_METHOD_SIGNATURE = Pattern.compile(
            "\\((\\[*([BCDFIJSZ]|L[^;<]+;))*\\)(V|\\[*([BCDFIJSZ]|L[^;<]+;))");
    /** The key of the declaration of the field in which a class keeps its assertion status. */
    private static final String ASSERTION_FIELD = "synthetic field $assertionsDisabled Z";
    private static final int INTERFACE_ASSERTION_FIELD_FLAGS =
            ACC_PUBLIC | ACC_STATIC | ACC_FINAL | ACC_SYNTHETIC;
    private static final int ACCESS_FLAGS = ACC_PUBLIC | ACC_PRIVATE | ACC_PROTECTED;

    /**
     * Methods whose effect outlives the program, so that the candidate could see what the
     * reference did, or whose output comes after the end of {@code main}.
     */
    private static final Set<String> LASTING_EFFECTS = Set.of(
            "java/lang/Runtime.addShutdownHook",
            "java/lang/Runtime.halt",
            "java/lang/System.clearProperty",
            "java/lang/System.getProperties",
            "java/lang/System.setIn",
            "java/lang/System.setProperties",
            "java/lang/System.setProperty",
            "java/lang/Thread.setDefaultUncaughtExceptionHandler",
            "java/util/Locale.setDefault",
            "java/util/TimeZone.setDefault");

    private static final PrintStream NULL_STREAM =
            new PrintStream(OutputStream.nullOutputStream(), true, StandardCharsets.UTF_8);

    /** The program that runs. The thread that takes it from here sends its result. */
    private static final AtomicReference<Running> RUNNING = new AtomicReference<>();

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
        Runtime.getRuntime().addShutdownHook(new Thread(() -> reportExit(out), "observe-exit"));
        out.writeInt(READY);
        out.flush();

        while (true) {
            int opcode = in.read();
            if (opcode == -1) {
                return;
            }
            if (opcode == OBSERVE_PAIR) {
                String name = readString(in);
                TreeMap<String, byte[]> referenceSet = readClassSet(in);
                TreeMap<String, byte[]> candidateSet = readClassSet(in);

                send(runOne(name, referenceSet, new TreeMap<>(), timeoutMs), out);
                send(runCandidate(name, referenceSet, candidateSet, timeoutMs), out);
            } else if (opcode == OBSERVE_CANDIDATE) {
                String name = readString(in);
                TreeMap<String, byte[]> referenceSet = readClassSet(in);
                TreeMap<String, byte[]> candidateSet = readClassSet(in);

                send(runCandidate(name, referenceSet, candidateSet, timeoutMs), out);
            } else if (opcode == COMPILE) {
                String classPath = readString(in);
                String[] sources = new String[in.readInt()];
                for (int i = 0; i < sources.length; i++) {
                    sources[i] = readString(in);
                }
                compileReference(classPath, sources, out);
                out.flush();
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

    /** A program that timed out may still run, so its result is the last one of this JVM. */
    private static void send(Result result, DataOutputStream out) throws IOException {
        result.writeTo(out);
        out.flush();
        if (result.status == TIMED_OUT) {
            Runtime.getRuntime().halt(124);
        }
    }

    private static void reportExit(DataOutputStream out) {
        Running running = RUNNING.getAndSet(null);
        if (running == null) {
            return;
        }
        try {
            send(running.result(new Outcome(EXITED, "")), out);
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }

    /** Check the candidate before running it. {@code reference} is empty if there is none. */
    private static Result runCandidate(
            String name,
            TreeMap<String, byte[]> reference,
            TreeMap<String, byte[]> candidate,
            long timeoutMs) {
        TreeMap<String, String> names = correspondingNames(reference, candidate);
        String structuralError = validateSet(name, reference, candidate, names);
        if (structuralError != null) {
            return new Result(
                    LOAD_FAILED,
                    StreamEvidence.empty(),
                    StreamEvidence.empty(),
                    "structural: " + structuralError);
        }
        return runOne(name, candidate, names, timeoutMs);
    }

    /**
     * The names in {@code reference} of the anonymous classes of {@code candidate}. Two classes
     * correspond if they are in corresponding classes and have the same declarations, also in
     * the classes inside them. The order of the numbers decides between equal ones. The result
     * is empty if a class of the candidate corresponds to none, or if one is malformed, which
     * the validation reports.
     */
    private static TreeMap<String, String> correspondingNames(
            TreeMap<String, byte[]> reference, TreeMap<String, byte[]> candidate) {
        TreeMap<String, String> shapes;
        TreeMap<String, String> candidateShapes;
        try {
            shapes = anonymousShapes(reference);
            candidateShapes = anonymousShapes(candidate);
        } catch (IllegalArgumentException malformed) {
            return new TreeMap<>();
        }
        TreeMap<String, String> names = new TreeMap<>(OUTER_FIRST);
        for (var item : candidateShapes.entrySet()) {
            String place = rename(enclosing(item.getKey()), names);
            String name = shapes.entrySet().stream()
                    .filter(other -> enclosing(other.getKey()).equals(place)
                            && other.getValue().equals(item.getValue())
                            && !names.containsValue(other.getKey()))
                    .map(other -> other.getKey())
                    .findFirst()
                    .orElse(null);
            if (name == null) {
                return new TreeMap<>();
            }
            names.put(item.getKey(), name);
        }
        // The candidate has no class with such a name, so a use of it is wrong.
        for (String name : List.copyOf(names.values())) {
            names.putIfAbsent(name, "unmatched " + name);
        }
        return names;
    }

    /** The declarations of each anonymous class and of those inside it, without the numbers. */
    private static TreeMap<String, String> anonymousShapes(TreeMap<String, byte[]> classes) {
        TreeMap<String, String> withoutNumbers = new TreeMap<>(OUTER_FIRST);
        TreeSet<String> ordered = new TreeSet<>(OUTER_FIRST);
        ordered.addAll(classes.keySet());
        for (String name : ordered) {
            byte[] bytes = classes.get(name);
            boolean isInside = name.indexOf('$') > 0;
            if (isInside && isAnonymous(ClassFile.of().parse(bytes)) && !isAssertionHelper(bytes)) {
                withoutNumbers.put(name, rename(enclosing(name), withoutNumbers) + "$");
            }
        }
        TreeMap<String, String> shapes = new TreeMap<>(OUTER_FIRST);
        for (String name : withoutNumbers.keySet()) {
            shapes.put(name, classes.entrySet().stream()
                    .filter(item -> (item.getKey() + "$").startsWith(name + "$"))
                    .map(item -> declarationFlags(item.getValue(), withoutNumbers).toString())
                    .sorted()
                    .collect(Collectors.joining()));
        }
        return shapes;
    }

    private static String enclosing(String anonymousClass) {
        return anonymousClass.substring(0, anonymousClass.lastIndexOf('$'));
    }

    /** The binary name of a class if those of the classes around it change as in {@code names}. */
    private static String rename(String name, TreeMap<String, String> names) {
        for (int end = name.length(); end > 0; end = name.lastIndexOf('$', end - 1)) {
            String renamed = names.get(name.substring(0, end));
            if (renamed != null) {
                return renamed + name.substring(end);
            }
        }
        return name;
    }

    /** {@code names} has the names in {@code reference} of the renumbered classes. */
    private static String validateSet(
            String entry,
            TreeMap<String, byte[]> reference,
            TreeMap<String, byte[]> candidate,
            TreeMap<String, String> names) {
        // The class of the reference that keeps the assertion status of an interface, by the
        // name of the interface.
        TreeMap<String, String> assertionHelpers = new TreeMap<>();
        if (!reference.isEmpty()) {
            TreeSet<String> found = new TreeSet<>();
            candidate.keySet().forEach(name -> found.add(rename(name, names)));
            TreeSet<String> all = new TreeSet<>(reference.keySet());
            all.addAll(found);
            for (var item : reference.entrySet()) {
                String helper = assertionHelper(item.getKey(), item.getValue(), reference);
                if (helper != null) {
                    assertionHelpers.put(item.getKey(), helper);
                }
            }
            for (String name : all) {
                if (!found.contains(name) && !assertionHelpers.containsValue(name)) {
                    return "missing class " + name;
                }
                if (!reference.containsKey(name)) {
                    return "unexpected class " + name;
                }
            }
        }
        if (!candidate.containsKey(entry)) {
            return "missing entry class " + entry;
        }
        for (var item : candidate.entrySet()) {
            String name = item.getKey();
            String error = validateStructure(
                    name,
                    name.equals(entry),
                    item.getValue(),
                    reference.get(rename(name, names)),
                    assertionHelpers,
                    names);
            if (error != null) {
                return name + ": " + error;
            }
        }
        // Verifying a class reads the superclasses of the others, so every class
        // must have the right ones first.
        for (var item : candidate.entrySet()) {
            String error = verifyBytecode(item.getValue(), candidate);
            if (error != null) {
                return item.getKey() + ": " + error;
            }
        }
        return null;
    }

    /**
     * The class of {@code reference} that keeps the assertion status of the class {@code name}
     * in its place, or null. The reference compiler emits such a class because an interface has
     * no field that is not public. All interfaces of a nest use the same one.
     */
    private static String assertionHelper(
            String name, byte[] classBytes, TreeMap<String, byte[]> reference) {
        for (PoolEntry entry : ClassFile.of().parse(classBytes).constantPool()) {
            if (entry instanceof FieldRefEntry field
                    && field.name().equalsString("$assertionsDisabled")) {
                String owner = binaryName(field.owner().asSymbol());
                byte[] helper = reference.get(owner);
                if (!owner.equals(name) && helper != null && isAssertionHelper(helper)) {
                    return owner;
                }
            }
        }
        return null;
    }

    private static boolean isAssertionHelper(byte[] classBytes) {
        ClassModel model = ClassFile.of().parse(classBytes);
        return (model.flags().flagsMask() & ACC_SYNTHETIC) != 0
                && model.fields().size() == 1
                && declarationKey(model.fields().getFirst(), new TreeMap<>()).equals(ASSERTION_FIELD)
                && model.methods().stream()
                        .allMatch(method -> method.methodName().equalsString("<clinit>"));
    }

    /** {@code names} has other names of classes for the description of an exception. */
    private static Result runOne(
            String name,
            TreeMap<String, byte[]> classes,
            TreeMap<String, String> names,
            long timeoutMs) {
        Running running = new Running(new SyncBuffer(), new SyncBuffer());
        PrintStream capturedOut = new PrintStream(running.stdout, true, StandardCharsets.UTF_8);
        PrintStream capturedErr = new PrintStream(running.stderr, true, StandardCharsets.UTF_8);
        FutureTask<Outcome> task = new FutureTask<>(() -> invoke(name, classes, names));
        Thread thread = new Thread(task, "observe-class");
        thread.setDaemon(true);

        System.setOut(capturedOut);
        System.setErr(capturedErr);
        RUNNING.set(running);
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
        }
        if (!RUNNING.compareAndSet(running, null)) {
            // The program ends the JVM, and the shutdown hook sends its result.
            while (true) {
                LockSupport.park();
            }
        }
        System.setOut(NULL_STREAM);
        System.setErr(NULL_STREAM);
        return running.result(outcome);
    }

    private static Outcome invoke(
            String name, TreeMap<String, byte[]> classes, TreeMap<String, String> names) {
        try {
            FrameNames frameNames = new FrameNames(accessorHosts(classes), names);
            SetClassLoader loader = new SetClassLoader(classes);
            Thread.currentThread().setContextClassLoader(loader);
            for (String declared : classes.keySet()) {
                // Listing the methods links the class, and so verifies it, without
                // initializing it.
                loader.loadClass(declared).getDeclaredMethods();
            }
            Method main = loader.loadClass(name).getMethod("main", String[].class);
            main.setAccessible(true);
            try {
                main.invoke(null, (Object) new String[0]);
                return new Outcome(RETURNED, "");
            } catch (InvocationTargetException e) {
                Throwable cause = e.getCause() == null ? e : e.getCause();
                return new Outcome(THREW, throwableDetail(cause, frameNames));
            } catch (ExceptionInInitializerError | StackOverflowError e) {
                return new Outcome(THREW, throwableDetail(e, frameNames));
            }
        } catch (Throwable t) {
            return new Outcome(LOAD_FAILED, throwableDetail(t));
        }
    }

    /**
     * The classes whose methods with the name of an accessor are all accessors. These names are
     * left to the compiler.
     */
    private static Set<String> accessorHosts(TreeMap<String, byte[]> classes) {
        TreeSet<String> hosts = new TreeSet<>();
        classes.forEach((name, bytes) -> {
            List<MethodModel> named = ClassFile.of().parse(bytes).methods().stream()
                    .filter(method -> hasAccessorName(method.methodName().stringValue()))
                    .toList();
            if (!named.isEmpty() && named.stream().allMatch(Observe::isAccessor)) {
                hosts.add(name);
            }
        });
        return hosts;
    }

    private static boolean hasAccessorName(String method) {
        return method.matches("access[$-][0-9]+");
    }

    /**
     * Whether a class has the method only for the code of classes that it encloses. An accessor
     * of an instance member can be static, with the object as a parameter, or private.
     */
    private static boolean isAccessor(MethodModel method) {
        int flags = method.flags().flagsMask();
        return hasAccessorName(method.methodName().stringValue())
                && (flags == (ACC_STATIC | ACC_SYNTHETIC) || flags == (ACC_PRIVATE | ACC_SYNTHETIC));
    }

    /**
     * Compares the declarations with those of {@code reference} unless it is null.
     * {@code assertionHelpers} names the class in which the reference keeps the assertion
     * status of an interface, by the name of the interface, and {@code names} is for
     * {@link #compareDeclarations}.
     */
    private static String validateStructure(
            String name,
            boolean isEntry,
            byte[] classBytes,
            byte[] reference,
            TreeMap<String, String> assertionHelpers,
            TreeMap<String, String> names) {
        try {
            String rawError = validateRawClassFraming(classBytes);
            if (rawError != null) {
                return rawError;
            }
            ClassModel model = ClassFile.of().parse(classBytes);
            String declaredName = binaryName(model.thisClass().asSymbol());
            if (!declaredName.equals(name)) {
                return "declares class " + declaredName;
            }
            for (PoolEntry entry : model.constantPool()) {
                if (entry instanceof MethodRefEntry method) {
                    String target = method.owner().asInternalName() + "."
                            + method.name().stringValue();
                    if (LASTING_EFFECTS.contains(target)) {
                        return "calls " + target + ", whose effect outlives the program";
                    }
                }
            }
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
            String shapeError = validateClassShape(model, isEntry);
            if (shapeError != null || reference == null) {
                return shapeError;
            }
            return compareDeclarations(
                    rename(name, names), reference, classBytes, assertionHelpers, names);
        } catch (Throwable t) {
            return throwableDetail(t);
        }
    }

    private static String verifyBytecode(byte[] classBytes, TreeMap<String, byte[]> classes) {
        Function<ClassDesc, InputStream> declared = type -> {
            byte[] bytes = classes.get(binaryName(type));
            return bytes == null ? null : new ByteArrayInputStream(bytes);
        };
        try {
            List<VerifyError> errors = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(
                            ClassHierarchyResolver.ofResourceParsing(declared)
                                    .orElse(ClassHierarchyResolver.defaultResolver())))
                    .verify(classBytes);
            return errors.isEmpty() ? null : throwableDetail(errors.getFirst());
        } catch (Throwable t) {
            return throwableDetail(t);
        }
    }

    private static String binaryName(ClassDesc type) {
        String descriptor = type.descriptorString();
        return descriptor.substring(1, descriptor.length() - 1).replace('/', '.');
    }

    /**
     * Compares two classes with the name {@code name} in the reference. {@code names} has the
     * names there of the renumbered classes of the candidate.
     */
    private static String compareDeclarations(
            String name,
            byte[] referenceBytes,
            byte[] candidateBytes,
            TreeMap<String, String> assertionHelpers,
            TreeMap<String, String> names) {
        TreeMap<String, Integer> reference = declarationFlags(referenceBytes, new TreeMap<>());
        TreeMap<String, Integer> candidate = declarationFlags(candidateBytes, names);
        for (String helper : assertionHelpers.values()) {
            reference.remove("nest member " + helper.replace('.', '/'));
        }
        String assertionHelper = assertionHelpers.get(name);
        if (assertionHelper != null
                && !candidate.remove(ASSERTION_FIELD, INTERFACE_ASSERTION_FIELD_FLAGS)) {
            return "no assertion status although the reference has the class " + assertionHelper;
        }
        TreeSet<String> declarations = new TreeSet<>(reference.keySet());
        declarations.addAll(candidate.keySet());
        for (String declaration : declarations) {
            Integer expected = reference.get(declaration);
            Integer actual = candidate.get(declaration);
            if (!Objects.equals(expected, actual)) {
                return String.format("declaration mismatch: %s (expected flags=%s, got flags=%s)",
                        declaration, describeFlags(expected), describeFlags(actual));
            }
        }
        return null;
    }

    private static String describeFlags(Integer flags) {
        return flags == null ? "none" : String.format("0x%04x", flags);
    }

    /**
     * Access flags of the class, with its supertypes, and of every member except
     * {@code <clinit>} and accessors. The keys have the generic types. The key of a method has the
     * exceptions that it declares, and the flags of its parameters if the class file has them. The
     * reference compiler differs there from JLS 25 §13.1 and JVMS 25 §4.7.24: it marks hidden
     * parameters as final, and in the constructors of local and anonymous classes, and of classes
     * in them, it gives some the wrong mark or none. So neither this final nor the parameter flags
     * of these constructors count.
     * The classes of the nest have no flags of their own there.
     * The order of the captured variables of a local or anonymous class is left to the compiler,
     * so it does not count. The class file of a class does not tell how many of them the
     * constructor that encloses it has, so the enclosing constructor is compared without the order
     * of all its parameters.
     * The keys have the names of classes as {@code names} changes them.
     */
    private static TreeMap<String, Integer> declarationFlags(
            byte[] classBytes, TreeMap<String, String> names) {
        ClassModel model = ClassFile.of().parse(classBytes);
        TreeMap<String, Integer> flags = new TreeMap<>();
        String header = "class extends "
                + model.superclass().map(type -> className(type, names)).orElse("nothing")
                + model.interfaces().stream()
                        .map(type -> " implements " + className(type, names))
                        .collect(Collectors.joining())
                + signature(model, names);
        flags.put(header, model.flags().flagsMask());
        int captured = 0;
        for (FieldModel field : model.fields()) {
            String key = declarationKey(field, names) + signature(field, names);
            if (isCapturedVariable(field)) {
                captured++;
                // Variables with the same name have a number, which depends on the order.
                key = key.replaceFirst("\\$[0-9]+ ", " ");
            }
            while (flags.containsKey(key)) {
                key += " again";
            }
            flags.put(key, field.flags().flagsMask());
        }
        for (MethodModel method : model.methods()) {
            String name = method.methodName().stringValue();
            if (!"<clinit>".equals(name) && !isAccessor(method)) {
                String type = renameTypes(method.methodType().stringValue(), names);
                flags.put(
                        "method " + name
                                + ("<init>".equals(name) ? sortLastParameters(type, captured) : type)
                                + signature(method, names)
                                + parameterFlags(method, model) + exceptions(method, isAnonymous(model), names),
                        method.flags().flagsMask());
            }
        }
        String self = model.thisClass().asInternalName();
        model.findAttribute(Attributes.innerClasses()).ifPresent(attribute -> {
            for (InnerClassInfo entry : attribute.classes()) {
                String inner = entry.innerClass().asInternalName();
                String outer = entry.outerClass().map(type -> type.asInternalName()).orElse("");
                boolean isLocalInside = outer.isEmpty() && (entry.flagsMask() & ACC_SYNTHETIC) == 0
                        && inner.startsWith(self + "$");
                if (self.equals(inner) || self.equals(outer) || isLocalInside) {
                    String name = entry.innerName().map(text -> text.stringValue()).orElse("");
                    flags.put(
                            "nested class " + className(entry.innerClass(), names) + " of "
                                    + entry.outerClass().map(type -> className(type, names)).orElse("")
                                    + " as " + name,
                            entry.flagsMask());
                }
            }
        });
        model.findAttribute(Attributes.enclosingMethod()).ifPresent(attribute -> {
            String method = attribute.enclosingMethod().map(place -> {
                String name = place.name().stringValue();
                String type = renameTypes(place.type().stringValue(), names);
                int all = MethodTypeDesc.ofDescriptor(type).parameterCount();
                return name + ("<init>".equals(name) ? sortLastParameters(type, all) : type);
            }).orElse("an initializer");
            flags.put("declared by " + method + " of "
                    + className(attribute.enclosingClass(), names), 0);
        });
        model.findAttribute(Attributes.nestHost()).ifPresent(
                attribute -> flags.put("nest host " + className(attribute.nestHost(), names), 0));
        model.findAttribute(Attributes.nestMembers()).ifPresent(attribute -> attribute.nestMembers()
                .forEach(type -> flags.put("nest member " + className(type, names), 0)));
        return flags;
    }

    /** The internal name of a class, changed as in {@code names}. */
    private static String className(ClassEntry type, TreeMap<String, String> names) {
        return rename(type.asInternalName().replace('/', '.'), names).replace('.', '/');
    }

    /** A descriptor with the names of its classes changed as in {@code names}. */
    private static String renameTypes(String descriptor, TreeMap<String, String> names) {
        return CLASS_TYPE.matcher(descriptor).replaceAll(type -> Matcher.quoteReplacement(
                "L" + rename(type.group(1).replace('/', '.'), names).replace('.', '/') + ";"));
    }

    /**
     * The generic types of a class or member (JVMS 25 §4.7.9). A bound {@code Object} of a wildcard
     * can be written or left out (JLS 25 §4.5.1). The reference compiler also writes a signature
     * without a type argument or type variable for some constructors with hidden parameters. JVMS 25
     * §4.7.9 does not ask for it, so it does not count.
     */
    private static String signature(AttributedElement element, TreeMap<String, String> names) {
        boolean isConstructor = element instanceof MethodModel method
                && "<init>".equals(method.methodName().stringValue());
        return element.findAttribute(Attributes.signature())
                .map(attribute -> attribute.signature().stringValue())
                .filter(text -> !isConstructor || !ERASED_METHOD_SIGNATURE.matcher(text).matches())
                .map(text -> text.replace("+Ljava/lang/Object;", "*"))
                .map(text -> CLASS_IN_SIGNATURE.matcher(text).replaceAll(
                        type -> Matcher.quoteReplacement("L"
                                + rename(type.group(1).replace('/', '.'), names).replace('.', '/'))))
                .map(text -> " with signature " + text)
                .orElse("");
    }

    private static boolean isCapturedVariable(FieldModel field) {
        return (field.flags().flagsMask() & ACC_SYNTHETIC) != 0
                && field.fieldName().stringValue().startsWith("val$");
    }

    /** The method descriptor {@code type} with its last {@code count} parameters in order. */
    private static String sortLastParameters(String type, int count) {
        MethodTypeDesc parsed = MethodTypeDesc.ofDescriptor(type);
        List<String> parameters = parsed.parameterList().stream()
                .map(parameter -> parameter.descriptorString())
                .collect(Collectors.toCollection(ArrayList::new));
        int size = parameters.size();
        parameters.subList(Math.max(0, size - count), size).sort(null);
        return "(" + String.join("", parameters) + ")" + parsed.returnType().descriptorString();
    }

    /** Whether the class is local or anonymous, or inside such a class. */
    private static boolean isInLocalClass(ClassModel model) {
        TreeMap<String, String> outers = new TreeMap<>();
        model.findAttribute(Attributes.innerClasses()).ifPresent(attribute -> attribute.classes()
                .forEach(entry -> outers.put(
                        entry.innerClass().asInternalName(),
                        entry.outerClass().map(type -> type.asInternalName()).orElse(""))));
        String name = model.thisClass().asInternalName();
        // Removing the entries ends the loop also for classes that contain each other.
        for (String outer = outers.remove(name); outer != null; outer = outers.remove(name)) {
            name = outer;
        }
        return name.isEmpty();
    }

    private static boolean isAnonymous(ClassModel model) {
        return model.findAttribute(Attributes.innerClasses())
                .map(attribute -> attribute.classes().stream()
                        .anyMatch(entry -> entry.innerClass().equals(model.thisClass())
                                && entry.innerName().isEmpty()))
                .orElse(false);
    }

    private static String declarationKey(FieldModel field, TreeMap<String, String> names) {
        // The name has a number if a declared field has the usual one, and another form in an
        // interface.
        if ((field.flags().flagsMask() & ACC_SYNTHETIC) != 0
                && field.fieldType().equalsString("Z")
                && field.fieldName().stringValue()
                        .matches("\\$assertions(Disabled|-disabled)(\\$[0-9]+)?")) {
            return ASSERTION_FIELD;
        }
        return "field " + field.fieldName().stringValue() + " "
                + renameTypes(field.fieldType().stringValue(), names);
    }

    private static String parameterFlags(MethodModel method, ClassModel model) {
        if ("<init>".equals(method.methodName().stringValue()) && isInLocalClass(model)) {
            return "";
        }
        return method.findAttribute(Attributes.methodParameters())
                .map(attribute -> attribute.parameters().stream()
                        .map(parameter -> describeFlags(withoutHiddenFinal(parameter.flagsMask())))
                        .collect(Collectors.joining(", ", " with parameters ", "")))
                .orElse("");
    }

    private static int withoutHiddenFinal(int flags) {
        return (flags & (ACC_SYNTHETIC | ACC_MANDATED)) != 0 ? flags & ~ACC_FINAL : flags;
    }

    /** The constructor of an anonymous class has no clause that gives the order. */
    private static String exceptions(
            MethodModel method, boolean isAnonymousClass, TreeMap<String, String> names) {
        boolean hasClause = !isAnonymousClass
                || !"<init>".equals(method.methodName().stringValue());
        return method.findAttribute(Attributes.exceptions())
                .map(attribute -> attribute.exceptions().stream()
                        .map(type -> className(type, names))
                        .sorted(hasClause ? (left, right) -> 0 : Comparator.naturalOrder())
                        .collect(Collectors.joining(", ", " throws ", "")))
                .orElse("");
    }

    private static String validateInterfaceHeader(ClassModel model) {
        int flags = model.flags().flagsMask();
        if ((flags & (ACC_ABSTRACT | ACC_FINAL | ACC_SUPER)) != ACC_ABSTRACT) {
            return String.format("invalid interface flags 0x%04x", flags);
        }
        String superclass = model.superclass().map(type -> type.asInternalName()).orElse("nothing");
        if (!"java/lang/Object".equals(superclass)) {
            return "interface extends " + superclass;
        }
        for (FieldModel field : model.fields()) {
            int fieldFlags = field.flags().flagsMask();
            boolean isAssertionStatus = fieldFlags == INTERFACE_ASSERTION_FIELD_FLAGS
                    && declarationKey(field, new TreeMap<>()).equals(ASSERTION_FIELD);
            if (fieldFlags != (ACC_PUBLIC | ACC_STATIC | ACC_FINAL) && !isAssertionStatus) {
                return String.format("invalid interface field %s (flags=0x%04x)",
                        field.fieldName().stringValue(), fieldFlags);
            }
        }
        return null;
    }

    private static String validateClassShape(ClassModel model, boolean isEntry) {
        int classFlags = model.flags().flagsMask();
        boolean isInterface = (classFlags & ACC_INTERFACE) != 0;
        if (isInterface) {
            String error = validateInterfaceHeader(model);
            if (error != null) {
                return error;
            }
        }
        boolean isAbstractClass = (classFlags & ACC_ABSTRACT) != 0;
        if (isAbstractClass && (classFlags & ACC_FINAL) != 0) {
            return String.format("abstract class must not be final (flags=0x%04x)", classFlags);
        }

        Set<String> constructors = new HashSet<>();
        int mainCount = 0;
        int clinitCount = 0;

        for (MethodModel method : model.methods()) {
            String methodName = method.methodName().stringValue();
            String desc = method.methodType().stringValue();
            int flags = method.flags().flagsMask();
            boolean hasCode = method.code().isPresent();
            boolean isAbstract = (flags & ACC_ABSTRACT) != 0;

            // The parameters for captured variables of a constructor follow the array.
            if ((flags & ACC_VARARGS) != 0 && !desc.substring(0, desc.indexOf(')')).contains("[")) {
                return String.format(
                        "variable arity method %s%s without an array parameter", methodName, desc);
            }

            if (isInterface && !"<clinit>".equals(methodName)) {
                boolean isValid = hasCode
                        ? flags == (ACC_PUBLIC | ACC_BRIDGE | ACC_SYNTHETIC)
                                || (flags & ~(ACC_STATIC | ACC_VARARGS)) == ACC_PUBLIC
                                || (flags & ~(ACC_STATIC | ACC_VARARGS)) == ACC_PRIVATE
                        : (flags & ~ACC_VARARGS) == (ACC_PUBLIC | ACC_ABSTRACT);
                if (!isValid || "<init>".equals(methodName)) {
                    return String.format(
                            "invalid interface method %s%s (flags=0x%04x, hasCode=%b)",
                            methodName, desc, flags, hasCode);
                }
            }

            if (isAbstract
                    && (hasCode
                            || !isAbstractClass
                            || (flags & (ACC_PRIVATE | ACC_STATIC | ACC_FINAL)) != 0)) {
                return String.format(
                        "invalid abstract method %s%s (flags=0x%04x, hasCode=%b)",
                        methodName, desc, flags, hasCode);
            }

            if (isEntry
                    && "main".equals(methodName)
                    && desc.startsWith("([Ljava/lang/String;)")
                    && !"([Ljava/lang/String;)V".equals(desc)) {
                return "non-void main method descriptor: " + desc;
            }

            if ("<init>".equals(methodName)) {
                if (!constructors.add(desc)) {
                    return "duplicate <init>" + desc + " constructor";
                }
                if (!desc.endsWith(")V")
                        || (flags & ~(ACCESS_FLAGS | ACC_VARARGS)) != 0
                        || Integer.bitCount(flags & ACCESS_FLAGS) > 1
                        || !hasCode) {
                    return String.format(
                            "invalid <init>%s constructor shape (flags=0x%04x, hasCode=%b)",
                            desc, flags, hasCode);
                }
            } else if (isEntry
                    && "main".equals(methodName)
                    && "([Ljava/lang/String;)V".equals(desc)) {
                mainCount++;
                if (mainCount > 1) {
                    return "duplicate main([Ljava/lang/String;)V method";
                }
                if ((flags & (ACC_PUBLIC | ACC_STATIC)) != (ACC_PUBLIC | ACC_STATIC)
                        || (flags & ACC_NATIVE) != 0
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
                        || (flags & ACC_NATIVE) != 0
                        || !hasCode) {
                    return String.format(
                            "invalid <clinit> method shape (desc=%s, flags=0x%04x, hasCode=%b)",
                            desc, flags, hasCode);
                }
            } else if (!hasCode && !isAbstract && (flags & ACC_NATIVE) == 0) {
                return "method " + methodName + desc + " has no code";
            }
        }

        if (!isInterface && constructors.isEmpty()) {
            return "missing <init> constructor";
        }
        if (isEntry && mainCount == 0) {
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
        return throwableDetail(t, new FrameNames(Set.of(), new TreeMap<>()));
    }

    /** {@code frameNames} is for {@link #appendObservedFrames}. */
    private static String throwableDetail(Throwable t, FrameNames frameNames) {
        return throwableDetail(t, frameNames, 0);
    }

    private static String throwableDetail(Throwable t, FrameNames frameNames, int depth) {
        if (t == null) {
            return "java.lang.Throwable";
        }
        StringBuilder detail =
                new StringBuilder(rename(t.getClass().getName(), frameNames.renumbered));
        // The class of the program can override the methods.
        try {
            if (t instanceof ExceptionInInitializerError && depth < MAX_THROWABLE_DEPTH) {
                Throwable cause = t.getCause();
                if (cause != null) {
                    return detail + ": " + throwableDetail(cause, frameNames, depth + 1);
                }
            }
            String message = t.getMessage();
            if (message != null && !message.isEmpty()) {
                detail.append(": ").append(withoutLoaderHash(message));
            }
            appendObservedFrames(detail, t, frameNames);
            Throwable cause = t.getCause();
            if (cause != null && depth < MAX_THROWABLE_DEPTH) {
                detail.append(" caused by ").append(throwableDetail(cause, frameNames, depth + 1));
            }
        } catch (Throwable failure) {
            detail.append(" whose description fails with ").append(failure.getClass().getName());
        }
        return detail.toString();
    }

    /**
     * A {@link ClassCastException} names the loader of a class with its identity hash, which
     * varies between runs.
     */
    private static String withoutLoaderHash(String message) {
        String loader = "loader '" + OBSERVED_LOADER_NAME + "'";
        return message.replaceAll(loader + " @[0-9a-f]+", loader);
    }

    /**
     * Append {@code Class.method(file:line)} for each frame of an observed class, innermost
     * first. A {@link VirtualMachineError} gets none: the depth of a stack overflow varies
     * between runs, and the JVM records traces only for the first few
     * {@link OutOfMemoryError}s of a process. A frame of an accessor has the same name for both
     * compilers if all methods of its class with such a name are accessors.
     */
    private static void appendObservedFrames(
            StringBuilder detail, Throwable t, FrameNames frameNames) {
        if (t instanceof VirtualMachineError) {
            return;
        }
        for (StackTraceElement frame : t.getStackTrace()) {
            if (OBSERVED_LOADER_NAME.equals(frame.getClassLoaderName())) {
                String method = frame.getMethodName();
                boolean isAccessor = hasAccessorName(method)
                        && frameNames.accessorHosts.contains(frame.getClassName());
                detail.append('\n')
                        .append(rename(frame.getClassName(), frameNames.renumbered))
                        .append('.')
                        .append(isAccessor ? "access$" : method)
                        .append('(')
                        .append(frame.getFileName())
                        .append(':')
                        .append(frame.getLineNumber())
                        .append(')');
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

    private static TreeMap<String, byte[]> readClassSet(DataInputStream in) throws IOException {
        TreeMap<String, byte[]> classes = new TreeMap<>();
        int count = in.readInt();
        for (int i = 0; i < count; i++) {
            String name = readString(in);
            if (classes.put(name, readFrame(in)) != null) {
                throw new IOException("duplicate class in set: " + name);
            }
        }
        return classes;
    }

    private static void compileReference(String classPath, String[] sources, DataOutputStream out)
            throws IOException {
        StringWriter text = new StringWriter();
        DiagnosticCollector<JavaFileObject> diagnostics = new DiagnosticCollector<>();
        TreeMap<String, ByteArrayOutputStream> classes = compile(classPath, sources, text, diagnostics);
        if (classes == null) {
            String file = "";
            int line = 0;
            boolean crashed = !text.toString().isEmpty();
            boolean foundError = false;
            for (var diagnostic : diagnostics.getDiagnostics()) {
                text.append(diagnostic.toString()).append('\n');
                if (foundError || diagnostic.getKind() != Diagnostic.Kind.ERROR) {
                    continue;
                }
                foundError = true;
                if (!crashed
                        && diagnostic.getSource() != null
                        && diagnostic.getLineNumber() != Diagnostic.NOPOS) {
                    file = diagnostic.getSource().getName();
                    line = Math.toIntExact(diagnostic.getLineNumber());
                }
            }
            out.writeInt(0);
            writeFrame(out, text.toString().getBytes(StandardCharsets.UTF_8));
            writeFrame(out, file.getBytes(StandardCharsets.UTF_8));
            out.writeInt(crashed ? CRASHED : line);
            return;
        }
        out.writeInt(1);
        out.writeInt(classes.size());
        for (var item : classes.entrySet()) {
            writeFrame(out, item.getKey().getBytes(StandardCharsets.UTF_8));
            writeFrame(out, item.getValue().toByteArray());
        }
    }

    /** The compiler finds other classes only in the JDK and in the directory {@code classPath},
     *  if that is not empty. Returns null if the compilation fails, with the reason in
     *  {@code diagnostics} or, for a crash of the compiler, in {@code text}. */
    private static TreeMap<String, ByteArrayOutputStream> compile(
            String classPath,
            String[] sources,
            StringWriter text,
            DiagnosticCollector<JavaFileObject> diagnostics) {
        JavaCompiler compiler = ToolProvider.getSystemJavaCompiler();
        try (MemoryFileManager files =
                new MemoryFileManager(compiler.getStandardFileManager(null, null, null))) {
            files.setClassPath(classPath);
            boolean compiled = compiler.getTask(
                            text,
                            files,
                            diagnostics,
                            List.of("-proc:none"),
                            null,
                            files.sources(sources))
                    .call();
            if (compiled) {
                return files.classes;
            }
        } catch (Throwable t) {
            text.append(throwableDetail(t));
        }
        return null;
    }

    /** Keeps the emitted classes in memory. */
    private static final class MemoryFileManager
            extends ForwardingJavaFileManager<StandardJavaFileManager> {
        private final TreeMap<String, ByteArrayOutputStream> classes = new TreeMap<>();

        MemoryFileManager(StandardJavaFileManager files) {
            super(files);
        }

        /** An empty list hides the class path of this JVM. */
        void setClassPath(String directory) throws IOException {
            List<Path> directories = directory.isEmpty() ? List.of() : List.of(Path.of(directory));
            fileManager.setLocationFromPaths(StandardLocation.CLASS_PATH, directories);
        }

        Iterable<? extends JavaFileObject> sources(String[] sources) {
            return fileManager.getJavaFileObjects(sources);
        }

        @Override
        public JavaFileObject getJavaFileForOutput(
                Location location, String className, JavaFileObject.Kind kind, FileObject sibling) {
            URI uri = URI.create("memory:///" + className.replace('.', '/') + kind.extension);
            return new SimpleJavaFileObject(uri, kind) {
                @Override
                public OutputStream openOutputStream() {
                    ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                    classes.put(className, bytes);
                    return bytes;
                }
            };
        }
    }

    private static final class SetClassLoader extends ClassLoader {
        private final TreeMap<String, byte[]> classes;

        SetClassLoader(TreeMap<String, byte[]> classes) {
            super(OBSERVED_LOADER_NAME, ClassLoader.getPlatformClassLoader());
            this.classes = classes;
        }

        @Override
        protected Class<?> findClass(String name) throws ClassNotFoundException {
            byte[] bytes = classes.get(name);
            if (bytes == null) {
                throw new ClassNotFoundException(name);
            }
            return defineClass(name, bytes, 0, bytes.length);
        }
    }

    private record Outcome(int status, String detail) {}

    /**
     * What the description of an exception needs: the classes whose accessors have the same
     * name in each frame, and the names of renumbered anonymous classes.
     */
    private record FrameNames(Set<String> accessorHosts, TreeMap<String, String> renumbered) {}

    private record Running(SyncBuffer stdout, SyncBuffer stderr) {
        Result result(Outcome outcome) {
            return new Result(
                    outcome.status, stdout.snapshot(), stderr.snapshot(), outcome.detail);
        }
    }

    private record Result(int status, StreamEvidence stdout, StreamEvidence stderr, String detail) {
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
