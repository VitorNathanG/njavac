import traces.Outer;

public class PackageTraces {
    public static void main(String[] args) {
        System.out.println(Outer.divide(6, 3));
        Outer.start(new int[1]);
    }
}
