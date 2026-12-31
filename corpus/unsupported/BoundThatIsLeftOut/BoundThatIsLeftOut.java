import leftout.Values;

public class BoundThatIsLeftOut {
    public static void main(String[] args) {
        System.out.println(Values.own().value.of(null)); // error: NJS1001
    }
}
