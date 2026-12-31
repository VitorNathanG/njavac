import withinclass.Sink;
import withinclass.Source;

public class LowerBoundWithinClass {
    public static void main(String[] args) {
        // `Integer` has the lower bound of the sink, and it is a `Number` by its class.
        Sink.ofInts().put(Source.ofInts().get().intValue());
        Sink.ofInts().put(Source.ofInts().get().compareTo(4));
        System.out.println(Sink.total + Source.ofInts().get().toString());
    }
}
