import aftercall.Use;

public class CaptureAfterCall {
    public static void main(String[] args) {
        System.out.println(Use.first(Use.plain("x"), Use.ofText().num)); // error: NJS1001
    }
}
