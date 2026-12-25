package capture;

public class Picker<T> {
    public static Picker<? super Integer> of() {
        return new Picker<Integer>();
    }

    public String single(T item) {
        return "T";
    }

    public String pick(T item) {
        return "T";
    }

    public String pick(Number item) {
        return "Number";
    }
}
