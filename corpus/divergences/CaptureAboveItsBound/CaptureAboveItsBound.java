import capture.Bin;

public class CaptureAboveItsBound {
    public static void main(String[] args) {
        System.out.println(Bin.of().put(Bin.of().items()));
    }
}
