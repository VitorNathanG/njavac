import bounded.Values;

public class CastToFinalBound {
    public static void main(String[] args) {
        Values.Plain plain = Values.plain().value;
        System.out.println(plain.size());
        System.out.println(((Values.Plain) Values.plain().value).size()); // javac: error
        System.out.println(Values.plain().value instanceof Values.Plain);
        System.out.println(Values.plain().value == plain);
        System.out.println((Values.Named) Values.none().value);
    }
}
