import distinct.Texts;

public class CastOfDistinctArguments {
    public static void main(String[] args) {
        System.out.println((String) Texts.any());
        System.out.println((Integer) Texts.any()); // error: NJS0001
    }
}
