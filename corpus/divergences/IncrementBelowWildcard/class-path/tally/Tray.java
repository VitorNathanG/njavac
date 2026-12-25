package tally;

public class Tray<T> {
    public T count;

    private Tray(T count) {
        this.count = count;
    }

    public static Tray<? extends Integer> shared = new Tray<Integer>(5);
}
