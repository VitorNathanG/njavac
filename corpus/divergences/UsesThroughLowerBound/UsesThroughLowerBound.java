import java.io.Serializable;
import uses.Mark;
import uses.Source;

public class UsesThroughLowerBound {
    public static void main(String[] args) {
        String[] uses = {
            "conditional receiver",
            "clone of conditional",
            "chain",
            "concatenation",
            "receiver",
            "variable",
            "instanceof",
            "monitor",
            "length",
            "loop",
            "field",
            "array field",
            "interface of element",
            "cast to interface",
            "interface of assignment",
            "interface of clone",
            "variable of interface"
        };
        for (String use : uses) {
            System.out.print(use + ": ");
            try {
                show(use, args.length == 0, 1, new String[] {"y"});
            } catch (ClassCastException e) {
                System.out.println("no such class");
            }
        }
    }

    static void print(Object value) {
        System.out.println(value);
    }

    static void show(String use, boolean isFirst, Integer one, String[] texts) {
        Source.load();
        switch (use) {
            // A conditional expression over an element or an array.
            case "conditional receiver" -> print(
                    (isFirst ? ((Integer[]) Source.any.whole.array)[1] : one).hashCode());
            case "clone of conditional" -> print(
                    (isFirst ? (Integer[]) Source.any.whole.array : texts).clone().length);
            // The value of an assignment to an element.
            case "chain" -> print(
                    ((Integer[]) Source.any.whole.array)[0]
                            = ((Integer[]) Source.any.whole.array)[1]
                            = ((Integer[]) Source.any.whole.array)[1]);
            case "concatenation" -> print(
                    "a" + (((Integer[]) Source.any.whole.array)[0]
                            = ((Integer[]) Source.any.whole.array)[1]));
            case "receiver" -> print(
                    (((Integer[]) Source.any.whole.array)[0]
                            = ((Integer[]) Source.any.whole.array)[1]).hashCode());
            case "variable" -> {
                Integer number =
                        ((Integer[]) Source.any.whole.array)[0]
                                = ((Integer[]) Source.any.whole.array)[1];
                print(number);
            }
            case "instanceof" -> print(
                    (((Integer[]) Source.any.whole.array)[0]
                            = ((Integer[]) Source.any.whole.array)[1]) instanceof Integer);
            case "monitor" -> {
                synchronized (((Integer[]) Source.any.whole.array)[0]
                        = ((Integer[]) Source.any.whole.array)[1]) {
                    print("locked");
                }
            }
            case "length" -> print(
                    (((Integer[][]) Source.any.whole.rows)[0]
                            = (Integer[]) Source.any.whole.array).length);
            case "loop" -> {
                for (Object value : ((Integer[][]) Source.any.whole.rows)[0] =
                        (Integer[]) Source.any.whole.array) {
                    print(value);
                }
            }
            // The value of an assignment to a field.
            case "field" -> {
                Source.any.whole.value = new Mark("value");
                print((Source.five.whole.value = Source.any.whole.value) instanceof Integer);
            }
            case "array field" -> print(
                    (Source.five.whole.array = (Integer[]) Source.any.whole.array).length);
            // The elements of both arrays have only interfaces in common.
            case "interface of element" -> print(
                    (isFirst ? (Integer[]) Source.any.whole.array : texts)[1]
                            instanceof Serializable);
            case "cast to interface" -> print((Serializable) (isFirst
                    ? (Integer[]) Source.any.whole.array : texts)[1]);
            case "interface of assignment" -> print(
                    ((isFirst ? (Integer[]) Source.any.whole.array : texts)[0]
                            = ((Integer[]) Source.any.whole.array)[1]) instanceof Serializable);
            case "interface of clone" -> print(
                    (isFirst ? (Integer[][]) Source.any.whole.rows : new String[1][])[0].clone()[0]
                            instanceof Serializable);
            case "variable of interface" -> {
                Serializable value = (isFirst ? (Integer[]) Source.any.whole.array : texts)[1];
                print(value);
            }
        }
    }
}
