package signatures;

public interface StoreObject {
    String put(Object item);

    String all(Object... items);

    String size(Object item);
}
