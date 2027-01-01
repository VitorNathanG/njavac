import leftmost.Held;

public class ClassOfLeftmostBound {
    public static void main(String[] args) {
        System.out.println(Held.kind(Held.task().get().getClass())); // error: NJS1001
    }
}
