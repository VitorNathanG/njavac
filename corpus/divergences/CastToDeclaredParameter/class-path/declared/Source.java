package declared;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;

public class Source<R, S> {
    public static Source<Integer, StringBuilder> builder() {
        return new Source<>();
    }

    public static Source<String, String> strings() {
        return new Source<>();
    }

    public static Source<String[], Object> objects() {
        return new Source<>();
    }

    /** A handle for a method with one parameter, which is an array. */
    public static MethodHandle count() throws ReflectiveOperationException {
        MethodType type = MethodType.methodType(void.class, Object[].class);
        return MethodHandles.lookup().findStatic(Source.class, "count", type);
    }

    static void count(Object[] items) {
        System.out.println(items == null ? "no array" : "array");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Texts<? super S> texts() {
        return new Texts();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Tasks<? super R> tasks() {
        return new Tasks();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Below<R, ? super S> below() {
        return new Below();
    }
}
