import below.Source;

public class AssignedThroughLowerBound {
    static Runnable give(boolean isRunnable) {
        return isRunnable ? Source.any().runTask() : Source.any().task(); // javac: error
    }

    public static void main(String[] args) {
        // The object is a `Runnable`, although its static type is no subtype of it without the
        // type variable.
        Runnable local = Source.any().runTask();
        local.run();
        local = Source.any().runTask().self();
        local.run();
        Source.any().task().work = Source.any().runTask();
        Runnable[] all = {Source.any().runTask()};
        all[0].run();
        give(true).run();
        Runnable none = null;
        try {
            none = Source.any().task();
        } catch (ClassCastException e) {
            System.out.println("local variable " + (none == null));
        }
        try {
            Source.any().task().work = Source.any().task();
        } catch (ClassCastException e) {
            System.out.println("field");
        }
        try {
            Runnable failed = all[0] = Source.any().task();
        } catch (ArrayStoreException e) {
            System.out.println("array element");
        }
        // The other checks of an array access come first.
        try {
            all[1] = Source.any().task();
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println("index");
        }
        try {
            Runnable[] some = {local, all == null ? local : Source.any().task()};
        } catch (ArrayStoreException e) {
            System.out.println("array initializer");
        }
        Runnable stored = all[0] = all == null ? local : Source.any().runTask();
        stored.run();
        try {
            give(false);
        } catch (ClassCastException e) {
            System.out.println("return");
        }
        try {
            for (Runnable each : Source.any().tasks()) {
                each.run();
            }
        } catch (ClassCastException e) {
            System.out.println("for");
        }
        try {
            int count = Source.any().count();
        } catch (ClassCastException e) {
            System.out.println("unboxing");
        }
    }
}
