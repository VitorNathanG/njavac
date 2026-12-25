import preferred.Named;

public class RawResultOfSubsignature {
    static String kind(Object value) {
        return "Object";
    }

    static String kind(String value) {
        return "String";
    }

    public static void main(String[] args) {
        System.out.println(kind(Named.of().names("a").get(0)));
    }
}
