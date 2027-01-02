package createdcompared;

public class Shelf<T> {
    public static Shelf<String> ofTexts() {
        return new Shelf<>();
    }

    public static Shelf<Integer> ofNumbers() {
        return new Shelf<>();
    }

    public class Book {}
}
