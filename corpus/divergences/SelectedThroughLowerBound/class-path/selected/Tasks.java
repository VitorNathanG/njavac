package selected;

public class Tasks<A extends Runnable, B extends Integer> {
    public void over(Runnable item) {
        System.out.println("Runnable");
    }

    public void over(Object item) {
        System.out.println("Object");
    }
}
