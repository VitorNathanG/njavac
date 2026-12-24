import java.lang.reflect.Field;

class ConstantFields {
    final int number = 5;
    final long large = 7L;
    final String text = "text";
    int early = read("number");

    int read(String name) {
        try {
            return ConstantFields.class.getDeclaredField(name).getInt(this);
        } catch (NoSuchFieldException | IllegalAccessException e) {
            return -1;
        }
    }
}

public class ConstantFieldReflection {
    public static void main(String[] args) throws ReflectiveOperationException {
        ConstantFields fields = new ConstantFields();
        System.out.println(fields.early + " " + fields.read("number") + " " + fields.read("missing"));
        Field large = ConstantFields.class.getDeclaredField("large");
        System.out.println(large.getLong(fields) + " " + fields.large);
        System.out.println(ConstantFields.class.getDeclaredField("text").get(fields));
        try {
            fields.read("text");
        } catch (IllegalArgumentException e) {
            System.out.println("no int");
        }
    }
}
