package inherit;

import java.util.ArrayList;
import java.util.List;

@SuppressWarnings({"rawtypes", "unchecked"})
public class Hold {
    public static class Num<T extends Number> {
    }

    public static class Texts<T extends List<Integer>> extends ArrayList<String> {
    }

    public interface AnyNumber {
        Number value();
    }

    public interface Integers {
        List<Integer> value();
    }

    public static class NumSource<S> {
        public Num<? super S> value() {
            return new Num();
        }
    }

    public static class TextsSource<S> {
        public Texts<? super S> value() {
            Texts texts = new Texts();
            texts.add("text");
            return texts;
        }
    }

    public static class OfNum extends NumSource<Num<?>> {
    }

    public static class OfTexts extends TextsSource<List<String>> {
    }
}
