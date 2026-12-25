import signatures.Source;

public class InheritedSignatures {
    public static void main(String[] args) {
        System.out.println(Source.store().put("a") + " " + Source.store().put(null));
        System.out.println(Source.store().all("a", 1) + " " + Source.store().all());
        System.out.println(Source.store().size("abc").length());
        System.out.println(Source.pair().join(1, "b"));
    }
}
