import task.Tasks;

public class InterfaceCastThroughLowerBound {
    public static void main(String[] args) {
        // `Task` is a subtype of `Runnable` here, so neither checks the object.
        System.out.println(Tasks.ANY.one() instanceof Runnable);
        Object task = (Runnable) Tasks.ANY.one();
        System.out.println(task instanceof Runnable);
        // The type of `value` is below `Runnable`, and the field can have each object.
        Tasks.store();
        System.out.println(Tasks.TEXT.one().value instanceof Runnable);
        Object value = (Runnable) Tasks.TEXT.one().value;
        System.out.println(value);
    }
}
