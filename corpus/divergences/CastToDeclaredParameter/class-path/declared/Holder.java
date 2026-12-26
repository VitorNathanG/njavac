package declared;

public class Holder<T, C extends CharSequence> {
    public static Holder<String, String> ofStrings() {
        return new Holder<>();
    }

    public void put(Object texts, T item) {
        System.out.println("item " + item);
    }

    public void read(Object texts, C item) {
        System.out.println("text " + item.length());
    }
}
