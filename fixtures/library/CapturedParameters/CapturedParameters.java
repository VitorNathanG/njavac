import capture.Source;

public class CapturedParameters {
    public static void main(String[] args) {
        boolean isEmpty = args.length == 0;
        Integer boxed = 5;

        System.out.println(Source.consumer().add(5));
        System.out.println(Source.consumer().add(isEmpty ? boxed : null));
        System.out.println(Source.producer().add(null));
        System.out.println(Source.sink().put(6));

        System.out.println(Source.sink().number(5) + " " + Source.sink().number(boxed));
        System.out.println(Source.closed().narrow(5) + " " + Source.closed().narrow(null));
        System.out.println(Source.chain().pick(null, null));

        System.out.println(Source.ordered().put("b") + " " + Source.ordered().put(boxed));
        System.out.println(Source.ordered().last = "c");
        System.out.println(Source.ordered().get());
        System.out.println(Source.states().put(Thread.State.NEW));

        System.out.println(Source.sink().above().put(boxed) + " " + Source.sink().above().above().put(7));
        System.out.println(Source.closed().above().put(null) + " " + Source.closed().above().narrow(5));
        System.out.println(Source.sink().aboveArrays().array(new Integer[3][]));

        System.out.println(Source.sink().array(new Integer[2]));
        System.out.println(Source.sink().all(1, isEmpty ? 2 : boxed));
        System.out.println(Source.sink().rows(new Integer[0], null));
        System.out.println(Source.rows().all(new Integer[0], null));
        System.out.println(Source.numbers().all() + " " + Source.integers().all(null, null));
    }
}
