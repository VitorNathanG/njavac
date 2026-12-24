import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;

public class VariableHandles {
    static VarHandle ints = MethodHandles.arrayElementVarHandle(Integer.TYPE.arrayType());
    static VarHandle strings = elementsOf("()[Ljava/lang/String;");
    static VarHandle wrappers = elementsOf("()[Ljava/lang/Integer;");

    static VarHandle elementsOf(String descriptor) {
        return MethodHandles.arrayElementVarHandle(
            MethodType.fromMethodDescriptorString(descriptor, null).returnType());
    }

    static int trace(String name, int value) {
        System.out.print(name + " ");
        return value;
    }

    static Object boxed(int[] values, int index) {
        return ints.get(values, index);
    }

    static void results(int[] values) {
        System.out.println((int) ints.get(values, 0));
        System.out.println((int) ((ints.get(values, 1))));
        System.out.println((long) ints.get(values, 1));
        System.out.println((long) (int) ints.get(values, 2));
        System.out.println((Integer) ints.get(values, 2));
        System.out.println((Number) ints.get(values, 2));
        System.out.println(ints.get(values, 2));
        System.out.println(boxed(values, 0).equals(boxed(values, 0)));
        System.out.println("concatenated " + ints.get(values, 1));
        System.out.println(ints.get(values, 1).toString().length());
        Object chosen = values.length > 2 ? ints.get(values, 2) : "none";
        System.out.println(chosen);
        ints.get(values, 0);
        ints.getAndAdd(values, 0, 5);
        System.out.println(values[0]);
    }

    static void updates(int[] values) {
        System.out.println(ints.compareAndSet(values, 0, 15, 20));
        System.out.println(ints.compareAndSet(values, 0, 15, 21));
        ints.compareAndSet(values, 0, 20, 22);
        if (ints.compareAndSet(values, 0, 22, 23) && !ints.weakCompareAndSet(values, 0, 0, 1)) {
            System.out.println("swapped " + values[0]);
        }
        System.out.println((int) ints.getAndAdd(values, 1, 7) + (int) ints.getAcquire(values, 1));
        ints.setRelease(values, trace("index", 2), trace("value", 9));
        System.out.println((int) ints.compareAndExchange(values, 2, 9, 11));
        byte small = -3;
        ints.set(values, 0, small);
        ints.set(values, 1, 'a');
        ints.set(values, 2, values.length == 3 ? 4 : 5);
        System.out.println(values[0] + " " + values[1] + " " + values[2]);
        ints.set(values, (int) ints.get(values, 2) - 4, ints.get(values, 1));
        System.out.println(values[0]);
    }

    static void loops(int[] values) {
        int sum = 0;
        for (ints.set(values, 0, 0); (int) ints.get(values, 0) < 5; ints.getAndAdd(values, 0, 1)) {
            sum += (int) ints.get(values, 0) + (sum > 3 ? values[0] : 0);
        }
        do {
            sum--;
        } while (!ints.compareAndSet(values, 0, sum, 100));
        System.out.println(sum + " " + values[0]);
    }

    static void references(String[] names, boolean first) {
        strings.set(names, 0, "set");
        System.out.println((String) strings.get(names, 0));
        strings.set(names, 0, first ? "then" : "else");
        System.out.println(((String) strings.get(names, 0)).length());
        strings.set(names, 0, first ? null : "else");
        System.out.println(names[0]);
        strings.set(names, 1, null);
        strings.set(names, 0, (null));
        System.out.println(strings.compareAndSet(names, 1, null, "one"));
        System.out.println(names[0] + names[1]);
    }

    static void exact(int[] values, String[] names, Integer[] boxes, boolean first) {
        VarHandle exactInts = ints.withInvokeExactBehavior();
        exactInts.set(values, 0, 42);
        System.out.println((int) exactInts.get(values, 0));
        System.out.println(exactInts.compareAndSet(values, 0, 42, 43));
        System.out.println((int) exactInts.getAndAdd(values, 0, first ? 1 : 2));
        VarHandle exactStrings = strings.withInvokeExactBehavior();
        exactStrings.set(names, 0, (String) null);
        System.out.println((String) exactStrings.get(names, 0));
        Integer one = Integer.valueOf(1);
        Integer two = Integer.valueOf(2);
        VarHandle exactWrappers = wrappers.withInvokeExactBehavior();
        exactWrappers.set(boxes, 0, first ? one : two);
        System.out.println((Integer) exactWrappers.get(boxes, 0));
    }

    public static void main(String[] args) {
        int[] values = {10, 20, 30};
        results(values);
        updates(values);
        loops(values);
        references(new String[2], args.length == 0);
        exact(values, new String[1], new Integer[1], args.length == 0);
    }
}
