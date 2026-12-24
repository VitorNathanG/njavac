public class TraceInterfaceInitializer {
    public static void main(String[] args) {
        System.out.println(Ratios.NONE);
        System.out.println(Ratios.HALF);
    }
}

interface Ratios {
    int NONE = 0;
    Object FIRST = "first";
    int HALF =
        2
            / NONE;
}
