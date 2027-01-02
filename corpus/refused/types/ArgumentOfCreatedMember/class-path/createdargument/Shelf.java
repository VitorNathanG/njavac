package createdargument;

import java.util.ArrayList;
import java.util.List;

public class Shelf<T> {
    public static Shelf<String> ofTexts() {
        return new Shelf<>();
    }

    public static List<Integer> numbers() {
        return new ArrayList<>();
    }

    public class Book {
        public Book(List<T> pages) {}
    }
}
