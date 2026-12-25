package tally;

public class Small<T extends Short> {
    public T count;

    public static Small<? super Short> shared = new Small<Short>();
}
