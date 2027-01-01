package locals;

public class Store {
    public static Class<? extends Number> number;
    public static Class<? extends Runnable[]> tasks;
    public static Class<?> any;

    public static String kind(Class<? extends Number> type) {
        return "number";
    }

    public static String kind(Object value) {
        return "object";
    }

    public static String run(Class<? extends Runnable> type) {
        return "runnable";
    }

    public static String run(Object value) {
        return "object";
    }

    public static String tasks(Class<? extends Runnable[]> type) {
        return "tasks";
    }

    public static String tasks(Object value) {
        return "object";
    }

    public static String show(Runnable value) {
        return "runnable";
    }

    public static String show(Object value) {
        return "object";
    }
}
