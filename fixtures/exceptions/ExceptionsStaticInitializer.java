class FailingSettings {
    static int value = 3;

    static {
        System.out.println("settings");
        if (value == 3) {
            throw new IllegalStateException("settings " + value);
        }
    }
}

public class ExceptionsStaticInitializer {
    public static void main(String[] args) {
        System.out.println("start");
        System.out.println(FailingSettings.value);
    }
}
