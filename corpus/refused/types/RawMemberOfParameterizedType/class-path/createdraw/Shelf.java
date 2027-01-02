package createdraw;

public class Shelf<T> {
    public static Shelf<String> ofTexts() {
        return new Shelf<>();
    }

    public class Box<S> {}
}
