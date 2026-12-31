package leftout;

public class Values<T extends Cell<T>> {
    public T value;

    public static Values<? extends Own> own() {
        Values<Own> values = new Values<>();
        values.value = new Own();
        return values;
    }
}
