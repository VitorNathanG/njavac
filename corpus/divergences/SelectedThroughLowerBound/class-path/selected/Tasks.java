package selected;

public class Tasks<A extends Runnable, B extends Integer> {
    public void count(long item) {
        System.out.println("long " + item);
    }

    public void count(Object... items) {
        System.out.println("Object...");
    }

    public void over(Runnable item) {
        System.out.println("Runnable");
    }

    public void over(Object item) {
        System.out.println("Object");
    }
}
