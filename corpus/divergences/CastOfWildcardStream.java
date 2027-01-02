import java.util.ArrayList;
import java.util.stream.Stream;

public class CastOfWildcardStream {
    public static void main(String[] args) {
        Stream<?> values = new ArrayList<String>().stream();
        // `X` stands for the type variable of the wildcard. The supertypes
        // `BaseStream<X, Stream<X>>` and `BaseStream<String, Stream<String>>` are distinct.
        Stream<String> strings = (Stream<String>) values; // error: NJS0001
        System.out.println(strings.count());
    }
}
