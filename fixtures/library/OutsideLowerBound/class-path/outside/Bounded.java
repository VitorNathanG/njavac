package outside;

public class Bounded<S> {
    public static Bounded<String> text() {
        return new Bounded<>();
    }

    public static Bounded<?> unknown() {
        return new Bounded<>();
    }

    public static Bounded<Long> big() {
        return new Bounded<>();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Quantity<? super S> quantity() {
        return new Quantity();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Amount<? super S> amount() {
        return new Amount();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Marked<? super S> marked() {
        return new Marked();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public Ordered<? super S> ordered() {
        return new Ordered();
    }
}
