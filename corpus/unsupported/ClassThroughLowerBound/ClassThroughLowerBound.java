import throughbound.Hold;

public class ClassThroughLowerBound {
    public static void main(String[] args) {
        System.out.println(Hold.own().duo.value.equals("x")); // error: NJS1001
    }
}
